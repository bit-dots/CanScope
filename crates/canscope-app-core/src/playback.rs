use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use canscope_chartdata::SeriesKey;
use canscope_core::{CanFrame, CanFrameStream, StreamMetadata, TraceRecord};
use canscope_parser::{AscReader, FrameQuery, ParseError, TraceRecordType};
use canscope_playback::{
    LoopScope, PlaybackEngine, PlaybackError, PlaybackFrame, PlaybackMode, PlaybackState,
    PlaylistEngine, PlaylistEntry,
};
use thiserror::Error;

use crate::{
    DbcBinding, DbcConflictPolicy, DbcRegistryError, FrameFilter, FramePage, FrameRow, LoadState,
    PlaybackSnapshot, PlaybackStatus, ProjectConfig, SessionState, SourceChannelMapping,
    format_frame_time, matches_trace_filter_with_time,
    source::{AscSource, FrameSource},
};

const MAX_BATCH: usize = 4096;
const SOURCE_QUERY_PAGE_SIZE: usize = 512;

struct SourceQuery {
    entry_index: usize,
    query: FrameQuery,
    candidate_count: u64,
}

pub struct SourceQuerySnapshot {
    revision: u64,
    entries: Vec<SourceQueryEntrySnapshot>,
    dbc: crate::DbcRegistry,
}

struct SourceQueryEntrySnapshot {
    index_path: PathBuf,
    metadata: StreamMetadata,
    timestamp_origin: f64,
    file_name: String,
    file_path: String,
    enabled: bool,
    global_start_offset: f64,
    global_end_offset: Option<f64>,
    play_start_offset: f64,
    play_end_offset: Option<f64>,
    channel_mapping: HashMap<u8, u8>,
}

impl SourceQuerySnapshot {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn open_driver(&self) -> Result<PlaybackDriver, PlaybackDriverError> {
        let mut engine = PlaylistEngine::new();
        for entry in &self.entries {
            let reader = AscReader::open_query_index(
                &entry.index_path,
                entry.metadata.clone(),
                entry.timestamp_origin,
            )?;
            let source = AscSource::from_reader(reader, &entry.file_path);
            engine.add_entry(PlaylistEntry {
                engine: PlaybackEngine::new(source),
                file_name: entry.file_name.clone(),
                file_path: entry.file_path.clone(),
                enabled: entry.enabled,
                global_start_offset: entry.global_start_offset,
                global_end_offset: entry.global_end_offset,
                play_start_offset: entry.play_start_offset,
                play_end_offset: entry.play_end_offset,
            });
            engine.set_file_channel_mapping(&entry.file_path, entry.channel_mapping.clone())?;
        }

        let mut driver = PlaybackDriver::default();
        if !engine.entries().is_empty() {
            engine.set_dbcs(self.dbc.merged_dbcs())?;
            driver.session.engine = Some(engine);
        }
        driver.session.dbc = self.dbc.clone();
        driver.source_query_revision = self.revision;
        Ok(driver)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedSample {
    pub key: SeriesKey,
    pub timestamp: f64,
    pub value: f64,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistEntrySnapshot {
    pub file_name: String,
    pub file_path: String,
    pub enabled: bool,
    pub current: bool,
    pub start_time: Option<String>,
    pub timestamp_origin: f64,
    pub duration: Option<f64>,
    pub total_frames: Option<u64>,
    pub bus_count: u8,
    pub global_start_offset: f64,
    pub play_start_offset: f64,
    pub play_end_offset: Option<f64>,
    pub channel_mappings: Vec<SourceChannelMapping>,
}

#[derive(Clone, Debug, Default)]
pub struct PlaybackTick {
    pub frames: Vec<PlaybackFrame>,
    pub decoded: Vec<DecodedSample>,
    pub state_changed: bool,
}

#[derive(Debug, Error)]
pub enum PlaybackDriverError {
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Playback(#[from] PlaybackError),
    #[error(transparent)]
    Dbc(#[from] DbcRegistryError),
    #[error("playlist configuration requires playback to be stopped")]
    PlaylistMustBeStopped,
    #[error("source query count cache lock was poisoned")]
    SourceQueryCachePoisoned,
}

pub struct PlaybackDriver {
    pub session: SessionState,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    source_query_revision: u64,
    filtered_query_total_cache: Mutex<Option<(u64, FrameFilter, u64)>>,
}

impl Default for PlaybackDriver {
    fn default() -> Self {
        Self {
            session: SessionState::default(),
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
            source_query_revision: 0,
            filtered_query_total_cache: Mutex::new(None),
        }
    }
}

impl PlaybackDriver {
    pub fn add_asc(
        &mut self,
        path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
    ) -> Result<(), PlaybackDriverError> {
        if self.focus_source_path(path.as_ref()) {
            self.session.load = LoadState::Ready;
            self.refresh_snapshot();
            return Ok(());
        }
        self.session.load = LoadState::Indexing { indexed_frames: 0 };
        let reader = match AscReader::open_with_cache(&path, cache_dir) {
            Ok(reader) => reader,
            Err(error) => {
                self.session.load = LoadState::Error {
                    message: error.to_string(),
                };
                return Err(error.into());
            }
        };
        self.add_reader(reader, path.as_ref().to_path_buf())
    }

    pub fn add_reader(
        &mut self,
        reader: AscReader,
        path: impl Into<PathBuf>,
    ) -> Result<(), PlaybackDriverError> {
        let path = path.into();
        if self.focus_source_path(&path) {
            self.session.load = LoadState::Ready;
            self.refresh_snapshot();
            return Ok(());
        }
        let source = AscSource::from_reader(reader, path);
        let metadata = source.metadata().clone();
        let file_path = source.path().to_string_lossy().into_owned();
        let file_name = source
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| file_path.clone());
        let project_entry = self
            .session
            .project
            .config
            .playlist
            .as_ref()
            .and_then(|entries| {
                entries.iter().find(|entry| {
                    canonical_or_original(Path::new(&entry.file_path))
                        == canonical_or_original(Path::new(&file_path))
                })
            });
        let enabled = project_entry.is_none_or(|entry| entry.enabled);
        let play_start_offset = project_entry.map_or(0.0, |entry| entry.play_start_offset);
        let play_end_offset = project_entry.and_then(|entry| entry.play_end_offset);
        let channel_mapping = project_entry.map_or_else(
            || project_channel_mapping(&self.session.project.config, &file_path),
            |entry| source_channel_mapping(&entry.channel_mappings),
        );
        let engine = self.session.engine.get_or_insert_with(PlaylistEngine::new);
        engine.add_entry(PlaylistEntry {
            engine: PlaybackEngine::new(source),
            file_name,
            file_path: file_path.clone(),
            enabled: true,
            global_start_offset: 0.0,
            global_end_offset: None,
            play_start_offset: 0.0,
            play_end_offset: None,
        });
        let entry_index = engine.entries().len() - 1;
        if !enabled {
            engine.toggle_entry(entry_index, false)?;
        }
        engine.set_entry_offsets(entry_index, play_start_offset, play_end_offset);
        engine.set_file_channel_mapping(&file_path, channel_mapping)?;
        engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        let total_duration = engine.total_duration();
        let total_frames = engine.total_frames();
        let enabled_files = engine
            .entries()
            .iter()
            .filter(|entry| entry.enabled)
            .count();
        self.session.source_meta.total_duration = total_duration;
        self.session.source_meta.total_frames = total_frames;
        self.session.source_meta.enabled_files = enabled_files;
        self.session.source_meta.time_origin = metadata
            .start_time
            .as_deref()
            .and_then(parse_timestamp_origin)
            .unwrap_or(0.0);
        self.session.source_meta.start_time = metadata.start_time;
        self.session.load = LoadState::Ready;
        self.sync_playlist_config();
        self.refresh_playlist_metadata();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        self.refresh_snapshot();
        Ok(())
    }

    pub fn focus_source_path(&mut self, path: impl AsRef<Path>) -> bool {
        let path = canonical_or_original(path.as_ref());
        let Some(engine) = &self.session.engine else {
            return false;
        };
        let Some(index) = engine
            .entries()
            .iter()
            .position(|entry| canonical_or_original(Path::new(&entry.file_path)) == path)
        else {
            return false;
        };
        let focused = self
            .session
            .engine
            .as_mut()
            .is_some_and(|engine| engine.focus_entry(index));
        if focused {
            self.session.revision = self.session.revision.saturating_add(1);
            self.refresh_snapshot();
        }
        true
    }

    pub fn import_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.dbc.import(path)?;
        self.refresh_dbcs_after_import()?;
        Ok(())
    }

    pub fn import_parsed_dbc(
        &mut self,
        path: impl AsRef<Path>,
        dbc: canscope_dbc::Dbc,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.dbc.import_parsed(path, dbc)?;
        self.refresh_dbcs_after_import()?;
        Ok(())
    }

    fn refresh_dbcs_after_import(&mut self) -> Result<(), PlaybackDriverError> {
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.sync_dbc_project_config();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn remove_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.dbc.remove(path);
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.sync_dbc_project_config();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn set_channel_dbcs(
        &mut self,
        bus_id: u8,
        enabled: bool,
        paths: Vec<std::path::PathBuf>,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session
            .dbc
            .set_channel_bindings(bus_id, enabled, paths)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.sync_dbc_project_config();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn remove_channel(&mut self, bus_id: u8) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.dbc.remove_channel(bus_id)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.sync_dbc_project_config();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn set_conflict_policy(
        &mut self,
        policy: DbcConflictPolicy,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.dbc.set_conflict_policy(policy)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.sync_dbc_project_config();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn set_chart_signals(&mut self, signals: impl IntoIterator<Item = SeriesKey>) {
        let next: std::collections::BTreeSet<_> = signals.into_iter().collect();
        if self.session.chart_signals != next {
            self.session.chart_signals = next;
            self.session.revision = self.session.revision.saturating_add(1);
        }
    }

    pub fn source_query_revision(&self) -> u64 {
        self.source_query_revision
    }

    pub fn source_query_snapshot(&self) -> SourceQuerySnapshot {
        let entries = self
            .session
            .engine
            .as_ref()
            .map_or_else(Vec::new, |engine| {
                engine
                    .entries()
                    .iter()
                    .map(|entry| SourceQueryEntrySnapshot {
                        index_path: entry.engine.stream().query_index_path().to_path_buf(),
                        metadata: entry.engine.metadata().clone(),
                        timestamp_origin: entry.engine.stream().timestamp_origin(),
                        file_name: entry.file_name.clone(),
                        file_path: entry.file_path.clone(),
                        enabled: entry.enabled,
                        global_start_offset: entry.global_start_offset,
                        global_end_offset: entry.global_end_offset,
                        play_start_offset: entry.play_start_offset,
                        play_end_offset: entry.play_end_offset,
                        channel_mapping: engine.file_channel_mapping(&entry.file_path),
                    })
                    .collect()
            });
        SourceQuerySnapshot {
            revision: self.source_query_revision,
            entries,
            dbc: self.session.dbc.clone(),
        }
    }

    pub fn playlist_entries(&self) -> Vec<PlaylistEntrySnapshot> {
        let Some(engine) = &self.session.engine else {
            return Vec::new();
        };
        let current_index = engine.current_entry_index();
        engine
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| PlaylistEntrySnapshot {
                file_name: entry.file_name.clone(),
                file_path: entry.file_path.clone(),
                enabled: entry.enabled,
                current: index == current_index,
                start_time: entry.engine.metadata().start_time.clone(),
                timestamp_origin: entry.engine.stream().timestamp_origin(),
                duration: entry.engine.metadata().duration,
                total_frames: entry.engine.metadata().total_frames,
                bus_count: entry.engine.metadata().bus_count,
                global_start_offset: entry.global_start_offset,
                play_start_offset: entry.play_start_offset,
                play_end_offset: entry.play_end_offset,
                channel_mappings: engine
                    .file_channel_mapping(&entry.file_path)
                    .into_iter()
                    .map(|(source_bus_id, logical_bus_id)| SourceChannelMapping {
                        source_bus_id,
                        logical_bus_id,
                    })
                    .collect(),
            })
            .collect()
    }

    pub fn set_playlist_entry_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        if let Some(engine) = &mut self.session.engine {
            engine.toggle_entry(index, enabled)?;
        }
        self.sync_playlist_config();
        self.refresh_playlist_metadata();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        self.refresh_snapshot();
        Ok(())
    }

    pub fn set_playlist_entry_offsets(
        &mut self,
        index: usize,
        start: f64,
        end: Option<f64>,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_entry_offsets(index, start, end);
        }
        self.sync_playlist_config();
        self.refresh_playlist_metadata();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        self.refresh_snapshot();
        Ok(())
    }

    pub fn remove_playlist_entries(
        &mut self,
        indices: &[usize],
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        let mut indices = indices.to_vec();
        indices.sort_unstable_by(|left, right| right.cmp(left));
        indices.dedup();
        if let Some(engine) = &mut self.session.engine {
            for index in indices {
                engine.remove_entry(index)?;
            }
            if engine.entries().is_empty() {
                self.session.engine = None;
            }
        }
        if self.session.engine.is_none() {
            self.session.project.config.playlist = Some(Vec::new());
            self.session.project.dirty = true;
        } else {
            self.sync_playlist_config();
        }
        self.refresh_playlist_metadata();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        self.refresh_snapshot();
        Ok(())
    }

    pub fn reorder_playlist_entry(
        &mut self,
        from: usize,
        to: usize,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        let Some(engine) = &mut self.session.engine else {
            return Ok(());
        };
        if from >= engine.entries().len() || to >= engine.entries().len() || from == to {
            return Ok(());
        }
        engine.reorder(from, to);
        self.sync_playlist_config();
        self.refresh_playlist_metadata();
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        self.refresh_snapshot();
        Ok(())
    }

    pub fn set_file_channel_mapping(
        &mut self,
        file_path: &str,
        mappings: Vec<SourceChannelMapping>,
    ) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        let Some(engine) = &mut self.session.engine else {
            return Ok(());
        };
        if !engine
            .entries()
            .iter()
            .any(|entry| entry.file_path == file_path)
        {
            return Ok(());
        }
        let mapping = source_channel_mapping(&mappings);
        engine.set_file_channel_mapping(file_path, mapping)?;
        let persisted_mappings: Vec<_> = mappings
            .into_iter()
            .filter(|mapping| mapping.source_bus_id != mapping.logical_bus_id)
            .collect();
        let config = &mut self.session.project.config;
        config
            .channel_mappings
            .retain(|entry| entry.file_path != file_path);
        config.channel_mappings.push(crate::FileChannelMapping {
            file_path: file_path.to_string(),
            mappings: persisted_mappings.clone(),
        });
        if let Some(playlist) = &mut config.playlist
            && let Some(entry) = playlist
                .iter_mut()
                .find(|entry| entry.file_path == file_path)
        {
            entry.channel_mappings = persisted_mappings;
        }
        self.sync_playlist_config();
        self.session.project.dirty = true;
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn query_frame_page(
        &self,
        filter: &FrameFilter,
        offset: u64,
        limit: usize,
    ) -> Result<FramePage, PlaybackDriverError> {
        let Some(engine) = &self.session.engine else {
            return Ok(FramePage {
                total: 0,
                offset,
                previous_timestamp: None,
                previous_frame: None,
                rows: Vec::new(),
            });
        };
        let limit = limit.min(SOURCE_QUERY_PAGE_SIZE);
        let page_end = offset.saturating_add(limit as u64);
        let needs_post_filter = !filter.name.trim().is_empty()
            || !filter.time_text.trim().is_empty()
            || !filter.channel_text.trim().is_empty()
            || !filter.dlc_text.trim().is_empty()
            || !filter.can_id.trim().is_empty();
        let cached_filtered_total = if !needs_post_filter {
            None
        } else {
            self.filtered_query_total_cache
                .lock()
                .map_err(|_| PlaybackDriverError::SourceQueryCachePoisoned)?
                .as_ref()
                .filter(|(revision, cached_filter, _)| {
                    *revision == self.source_query_revision && cached_filter == filter
                })
                .map(|(_, _, total)| *total)
        };
        let mut source_queries = Vec::new();
        for (entry_index, entry) in engine
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.enabled)
        {
            let source = entry.engine.stream();
            let origin = source.timestamp_origin();
            let source_start = origin + entry.play_start_offset;
            let source_end = entry
                .play_end_offset
                .or(source.metadata().duration)
                .map(|duration| origin + duration)
                .unwrap_or(f64::MAX);
            let query_start = filter
                .time_start
                .map(|time| source_start + time - entry.global_start_offset)
                .unwrap_or(source_start)
                .max(source_start);
            let query_end = filter
                .time_end
                .map(|time| source_start + time - entry.global_start_offset)
                .unwrap_or(source_end)
                .min(source_end);
            if query_start > query_end {
                continue;
            }

            let mapping = engine.file_channel_mapping(&entry.file_path);
            let bus_ids = (filter.frame_type != crate::FrameType::Lin)
                .then(|| filter.channel)
                .flatten()
                .map(|logical_bus| {
                    (0..16)
                        .filter(|source_bus| {
                            mapping.get(source_bus).copied().unwrap_or(*source_bus) == logical_bus
                        })
                        .collect::<Vec<_>>()
                });
            let (record_type, type_mask, type_value) = match filter.frame_type {
                crate::FrameType::Any => (None, 0, 0),
                crate::FrameType::Can => (Some(TraceRecordType::Can), 4 | 32, 0),
                crate::FrameType::CanFd => (Some(TraceRecordType::Can), 4, 4),
                crate::FrameType::Lin => (Some(TraceRecordType::Lin), 0, 0),
                crate::FrameType::Error => (Some(TraceRecordType::Can), 32, 32),
            };
            let (direction_mask, direction_value) = match filter.direction {
                crate::FrameDirection::Any => (0, 0),
                crate::FrameDirection::Rx => (8, 0),
                crate::FrameDirection::Tx => (8, 8),
            };
            let data_hex_contains: String = filter
                .data_hex
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect::<String>()
                .to_ascii_uppercase();
            let query = FrameQuery {
                record_type,
                can_id: None,
                time_start: Some(query_start),
                time_end: Some(query_end),
                bus_ids,
                flags_mask: type_mask | direction_mask,
                flags_value: type_value | direction_value,
                dlc: filter.dlc,
                data_hex_contains: (!data_hex_contains.is_empty()).then_some(data_hex_contains),
            };
            let (candidate_count, _) = source.query_trace_page(0, 0, &query)?;
            source_queries.push(SourceQuery {
                entry_index,
                query,
                candidate_count,
            });
        }

        let total_candidates = source_queries
            .iter()
            .map(|source_query| source_query.candidate_count)
            .sum();
        if filter.name.trim().is_empty()
            && filter.time_text.trim().is_empty()
            && filter.channel_text.trim().is_empty()
            && filter.dlc_text.trim().is_empty()
            && filter.can_id.trim().is_empty()
        {
            let mut rows = Vec::with_capacity(limit);
            let mut previous_timestamp = None;
            let mut previous_frame = None;
            let mut global_start = 0_u64;
            for source_query in &source_queries {
                let global_end = global_start + source_query.candidate_count;
                let selected_start = offset.max(global_start);
                let selected_end = page_end.min(global_end);
                if selected_start < selected_end {
                    let (entry, mapping) = source_entry(engine, source_query.entry_index);
                    let source = entry.engine.stream();
                    let source_offset = selected_start - global_start;
                    let include_previous = selected_start == offset && offset > global_start;
                    let read_offset = source_offset - u64::from(include_previous);
                    let read_limit =
                        (selected_end - selected_start) as usize + usize::from(include_previous);
                    let (_, mut records) =
                        source.query_trace_page(read_offset, read_limit, &source_query.query)?;
                    if include_previous {
                        if let Some((record, _)) = records.first() {
                            let mapped = map_source_record(record.clone(), entry, &mapping);
                            previous_timestamp = Some(mapped.timestamp());
                            previous_frame = Some(mapped);
                        }
                        records.remove(0);
                    }
                    rows.extend(records.into_iter().map(|(record, previous_timestamp)| {
                        self.frame_row(
                            map_source_record(record, entry, &mapping),
                            entry,
                            previous_timestamp,
                        )
                    }));
                } else if offset.checked_sub(1).is_some_and(|previous_index| {
                    previous_index >= global_start && previous_index < global_end
                }) {
                    let previous_index = offset - 1;
                    let (entry, mapping) = source_entry(engine, source_query.entry_index);
                    let source = entry.engine.stream();
                    let (_, mut previous) = source.query_trace_page(
                        previous_index - global_start,
                        1,
                        &source_query.query,
                    )?;
                    if let Some((record, _)) = previous.pop() {
                        let mapped = map_source_record(record, entry, &mapping);
                        previous_timestamp = Some(mapped.timestamp());
                        previous_frame = Some(mapped);
                    }
                }
                global_start = global_end;
            }
            return Ok(FramePage {
                total: total_candidates,
                offset,
                previous_timestamp,
                previous_frame,
                rows,
            });
        }

        let mut total = 0_u64;
        let mut previous_timestamp = None;
        let mut previous_frame = None;
        let mut rows = Vec::with_capacity(limit);
        'sources: for source_query in &source_queries {
            let (entry, mapping) = source_entry(engine, source_query.entry_index);
            let source = entry.engine.stream();
            for source_offset in (0..source_query.candidate_count).step_by(SOURCE_QUERY_PAGE_SIZE) {
                let (_, records) = source.query_trace_page(
                    source_offset,
                    SOURCE_QUERY_PAGE_SIZE,
                    &source_query.query,
                )?;
                for (record, raw_previous_timestamp) in records {
                    let row = self.frame_row(
                        map_source_record(record, entry, &mapping),
                        entry,
                        raw_previous_timestamp,
                    );
                    let formatted_time = if filter.time_text.trim().is_empty() {
                        None
                    } else {
                        Some(format_frame_time(
                            row.frame.timestamp(),
                            row.previous_timestamp,
                            row.time_origin,
                            filter.time_format,
                            row.start_time.as_deref(),
                        ))
                    };
                    if !matches_trace_filter_with_time(
                        &row.frame,
                        row.message_name.as_deref(),
                        filter,
                        formatted_time.as_deref(),
                    ) {
                        continue;
                    }
                    if total.checked_add(1) == Some(offset) {
                        previous_timestamp = Some(row.frame.timestamp());
                        previous_frame = Some(row.frame.clone());
                    }
                    if total >= offset && total < page_end {
                        rows.push(row);
                    }
                    total = total.saturating_add(1);
                    if cached_filtered_total.is_some() && total >= page_end {
                        break 'sources;
                    }
                }
            }
        }
        let page_total = if let Some(total) = cached_filtered_total {
            total
        } else {
            *self
                .filtered_query_total_cache
                .lock()
                .map_err(|_| PlaybackDriverError::SourceQueryCachePoisoned)? =
                Some((self.source_query_revision, filter.clone(), total));
            total
        };
        Ok(FramePage {
            total: page_total,
            offset,
            previous_timestamp,
            previous_frame,
            rows,
        })
    }

    fn frame_row(
        &self,
        frame: TraceRecord,
        entry: &PlaylistEntry<AscSource>,
        previous_timestamp: Option<f64>,
    ) -> FrameRow {
        let message_name = match &frame {
            TraceRecord::Can(can_frame) => self
                .session
                .dbc
                .message_name(can_frame.bus_id, can_frame.can_id, can_frame.is_extended)
                .map(str::to_owned),
            TraceRecord::Lin(_) => None,
        };
        FrameRow {
            frame,
            message_name,
            time_origin: entry.engine.stream().timestamp_origin() + entry.play_start_offset
                - entry.global_start_offset,
            start_time: entry.engine.metadata().start_time.clone(),
            previous_timestamp: previous_timestamp.map(|time| map_source_timestamp(time, entry)),
        }
    }

    pub fn frame_time_context(&self, frame: &PlaybackFrame) -> (f64, Option<String>) {
        let Some(entry) = frame
            .source_index
            .and_then(|index| self.session.engine.as_ref()?.entries().get(index))
        else {
            return (0.0, self.session.source_meta.start_time.clone());
        };
        (
            entry.engine.stream().timestamp_origin() + entry.play_start_offset
                - entry.global_start_offset,
            entry.engine.metadata().start_time.clone(),
        )
    }

    pub fn decode_frame_signals(
        &self,
        frame: &CanFrame,
    ) -> Result<Vec<canscope_dbc::DecodedSignal>, PlaybackDriverError> {
        Ok(self
            .session
            .dbc
            .decode_frame(frame.bus_id, frame)
            .map_err(DbcRegistryError::from)?
            .unwrap_or_default())
    }

    pub fn set_project(&mut self, project: ProjectConfig) -> Result<(), PlaybackDriverError> {
        self.ensure_playlist_stopped()?;
        self.session.project.config = project;
        if let Some(engine) = &mut self.session.engine {
            let playlist_config = self.session.project.config.playlist.clone();
            let entries: Vec<_> = engine
                .entries()
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let playlist_entry = playlist_config.as_ref().and_then(|entries| {
                        entries
                            .iter()
                            .find(|playlist_entry| playlist_entry.file_path == entry.file_path)
                    });
                    (
                        index,
                        entry.file_path.clone(),
                        playlist_entry
                            .map_or(entry.enabled, |playlist_entry| playlist_entry.enabled),
                        playlist_entry.map_or(entry.play_start_offset, |playlist_entry| {
                            playlist_entry.play_start_offset
                        }),
                        playlist_entry.and_then(|playlist_entry| playlist_entry.play_end_offset),
                        playlist_entry.map_or_else(
                            || {
                                project_channel_mapping(
                                    &self.session.project.config,
                                    &entry.file_path,
                                )
                            },
                            |playlist_entry| {
                                source_channel_mapping(&playlist_entry.channel_mappings)
                            },
                        ),
                    )
                })
                .collect();
            for (index, file_path, enabled, start, end, mapping) in entries {
                engine.toggle_entry(index, enabled)?;
                engine.set_entry_offsets(index, start, end);
                engine.set_file_channel_mapping(&file_path, mapping)?;
            }
        }
        self.sync_playlist_config();
        self.refresh_playlist_metadata();
        self.session.project.dirty = true;
        self.session.revision = self.session.revision.saturating_add(1);
        self.bump_source_query_revision();
        Ok(())
    }

    pub fn update_project_editor_fields(&mut self, editor: &ProjectConfig) {
        let current = &mut self.session.project.config;
        let mut updated = current.clone();
        updated.merge_editor_owned_fields_from(editor);
        if *current == updated {
            return;
        }
        *current = updated;
        self.session.project.dirty = true;
        self.session.revision = self.session.revision.saturating_add(1);
    }

    pub fn play(&mut self) -> Result<(), PlaybackDriverError> {
        self.session
            .engine
            .as_mut()
            .ok_or(PlaybackError::NoSource)?
            .play()?;
        self.refresh_snapshot();
        Ok(())
    }

    pub fn pause(&mut self) {
        if let Some(engine) = &mut self.session.engine {
            engine.pause();
        }
        self.refresh_snapshot();
    }

    pub fn stop(&mut self) {
        if let Some(engine) = &mut self.session.engine {
            engine.stop();
        }
        self.refresh_snapshot();
    }

    pub fn seek_to(&mut self, timestamp: f64) -> Result<(), PlaybackDriverError> {
        let engine = self
            .session
            .engine
            .as_mut()
            .ok_or(PlaybackError::NoSource)?;
        let was_playing = engine.state() == PlaybackState::Playing;
        engine.seek_to(timestamp)?;
        if was_playing {
            engine.pause();
        }
        self.refresh_snapshot();
        Ok(())
    }

    pub fn step_forward(&mut self) -> Result<Option<PlaybackTick>, PlaybackDriverError> {
        let Some(engine) = &mut self.session.engine else {
            return Err(PlaybackError::NoSource.into());
        };
        let Some(frame) = engine.step_forward()? else {
            return Ok(None);
        };
        let decoded = decoded_samples(&frame, &self.session.chart_signals);
        self.refresh_snapshot();
        Ok(Some(PlaybackTick {
            frames: vec![frame],
            decoded,
            state_changed: true,
        }))
    }

    pub fn step_back(&mut self) -> Result<Option<PlaybackTick>, PlaybackDriverError> {
        let Some(engine) = &mut self.session.engine else {
            return Err(PlaybackError::NoSource.into());
        };
        let Some(frame) = engine.step_back()? else {
            return Ok(None);
        };
        let decoded = decoded_samples(&frame, &self.session.chart_signals);
        self.refresh_snapshot();
        Ok(Some(PlaybackTick {
            frames: vec![frame],
            decoded,
            state_changed: true,
        }))
    }

    pub fn set_speed(&mut self, speed: f64) {
        if let Some(engine) = &mut self.session.engine {
            engine.set_speed(speed);
        }
        self.refresh_snapshot();
    }

    pub fn set_loop(&mut self, enabled: bool) {
        if let Some(engine) = &mut self.session.engine {
            engine.set_loop(enabled);
        }
        self.refresh_snapshot();
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) {
        self.playback_mode = mode;
        if let Some(engine) = &mut self.session.engine {
            engine.set_playback_mode(mode);
        }
        self.refresh_snapshot();
    }

    pub fn set_loop_scope(&mut self, scope: LoopScope) {
        self.loop_scope = scope;
        if let Some(engine) = &mut self.session.engine {
            engine.set_loop_scope(scope);
        }
    }

    pub fn tick(&mut self, now: Instant) -> Result<PlaybackTick, PlaybackDriverError> {
        let previous = self.session.playback.clone();
        let frames = if let Some(engine) = &mut self.session.engine {
            engine.next_batch_timed(MAX_BATCH, now)?
        } else {
            Vec::new()
        };
        let decoded = frames
            .iter()
            .flat_map(|frame| decoded_samples(frame, &self.session.chart_signals))
            .collect();
        self.refresh_snapshot();
        let state_changed = previous != self.session.playback;
        Ok(PlaybackTick {
            frames,
            decoded,
            state_changed,
        })
    }

    fn ensure_playlist_stopped(&self) -> Result<(), PlaybackDriverError> {
        if self
            .session
            .engine
            .as_ref()
            .is_some_and(|engine| engine.state() != PlaybackState::Stopped)
        {
            return Err(PlaybackDriverError::PlaylistMustBeStopped);
        }
        Ok(())
    }

    fn sync_dbc_project_config(&mut self) {
        let config = &mut self.session.project.config;
        config.dbc_resources = self
            .session
            .dbc
            .resources
            .iter()
            .map(|resource| resource.path.to_string_lossy().into_owned())
            .collect();
        config.channel_ids = self
            .session
            .dbc
            .channels
            .iter()
            .map(|channel| channel.bus_id)
            .collect();
        config.disabled_channel_ids = self
            .session
            .dbc
            .channels
            .iter()
            .filter(|channel| !channel.enabled)
            .map(|channel| channel.bus_id)
            .collect();
        config.dbc_bindings = self
            .session
            .dbc
            .channels
            .iter()
            .flat_map(|channel| {
                channel.dbc_paths.iter().map(|path| DbcBinding {
                    bus_id: channel.bus_id,
                    path: path.to_string_lossy().into_owned(),
                })
            })
            .collect();
        config.dbc_conflict_policy = self.session.dbc.conflict;
        self.session.project.dirty = true;
    }

    fn refresh_playlist_metadata(&mut self) {
        if let Some(engine) = &self.session.engine {
            self.session.source_meta.total_duration = engine.total_duration();
            self.session.source_meta.total_frames = engine.total_frames();
            self.session.source_meta.enabled_files = engine
                .entries()
                .iter()
                .filter(|entry| entry.enabled)
                .count();
            if let Some(entry) = engine.entries().iter().find(|entry| entry.enabled) {
                self.session.source_meta.start_time = entry.engine.metadata().start_time.clone();
                self.session.source_meta.time_origin = self
                    .session
                    .source_meta
                    .start_time
                    .as_deref()
                    .and_then(parse_timestamp_origin)
                    .unwrap_or(0.0);
            } else {
                self.session.source_meta.start_time = None;
                self.session.source_meta.time_origin = 0.0;
            }
        } else {
            self.session.source_meta.total_duration = None;
            self.session.source_meta.total_frames = None;
            self.session.source_meta.enabled_files = 0;
            self.session.source_meta.start_time = None;
            self.session.source_meta.time_origin = 0.0;
            self.session.load = LoadState::Idle;
        }
    }

    fn sync_playlist_config(&mut self) {
        let Some(engine) = &self.session.engine else {
            return;
        };
        let playlist = engine
            .entries()
            .iter()
            .map(|entry| crate::PlaylistEntryJson {
                file_path: entry.file_path.clone(),
                enabled: entry.enabled,
                play_start_offset: entry.play_start_offset,
                play_end_offset: entry.play_end_offset,
                channel_mappings: engine
                    .file_channel_mapping(&entry.file_path)
                    .into_iter()
                    .map(|(source_bus_id, logical_bus_id)| SourceChannelMapping {
                        source_bus_id,
                        logical_bus_id,
                    })
                    .collect(),
            })
            .collect();
        self.session.project.config.playlist = Some(playlist);
        self.session.project.dirty = true;
    }

    fn refresh_snapshot(&mut self) {
        let Some(engine) = &self.session.engine else {
            self.session.playback = PlaybackSnapshot::default();
            return;
        };
        let state = match engine.state() {
            PlaybackState::Stopped => PlaybackStatus::Stopped,
            PlaybackState::Playing => PlaybackStatus::Playing,
            PlaybackState::Paused => PlaybackStatus::Paused,
        };
        let next = PlaybackSnapshot {
            state,
            current_time: engine.global_time(),
            progress: engine.progress(),
            speed: engine.speed(),
            loop_enabled: engine.loop_enabled(),
            frame_count: engine.global_frame_count(),
        };
        if self.session.playback != next {
            self.session.playback = next;
            self.session.revision = self.session.revision.saturating_add(1);
        }
    }

    fn bump_source_query_revision(&mut self) {
        self.source_query_revision = self.source_query_revision.saturating_add(1);
    }
}

fn project_channel_mapping(project: &ProjectConfig, file_path: &str) -> HashMap<u8, u8> {
    let mappings = project
        .playlist
        .as_ref()
        .and_then(|entries| entries.iter().find(|entry| entry.file_path == file_path))
        .map(|entry| entry.channel_mappings.as_slice())
        .or_else(|| {
            project
                .channel_mappings
                .iter()
                .find(|entry| entry.file_path == file_path)
                .map(|entry| entry.mappings.as_slice())
        })
        .unwrap_or_default();
    source_channel_mapping(mappings)
}

fn source_channel_mapping(mappings: &[SourceChannelMapping]) -> HashMap<u8, u8> {
    mappings
        .iter()
        .map(|mapping| (mapping.source_bus_id, mapping.logical_bus_id))
        .collect()
}

fn source_entry(
    engine: &PlaylistEngine<AscSource>,
    index: usize,
) -> (&PlaylistEntry<AscSource>, HashMap<u8, u8>) {
    let entry = &engine.entries()[index];
    let mapping = engine.file_channel_mapping(&entry.file_path);
    (entry, mapping)
}

fn map_source_timestamp(timestamp: f64, entry: &PlaylistEntry<AscSource>) -> f64 {
    let origin = entry.engine.stream().timestamp_origin();
    entry.global_start_offset + timestamp - origin - entry.play_start_offset
}

fn map_source_record(
    mut record: TraceRecord,
    entry: &PlaylistEntry<AscSource>,
    mapping: &HashMap<u8, u8>,
) -> TraceRecord {
    if let TraceRecord::Can(frame) = &mut record {
        frame.bus_id = mapping.get(&frame.bus_id).copied().unwrap_or(frame.bus_id);
    }
    let timestamp = map_source_timestamp(record.timestamp(), entry);
    record.set_timestamp(timestamp);
    record
}

fn decoded_samples(
    frame: &PlaybackFrame,
    requested: &std::collections::BTreeSet<SeriesKey>,
) -> Vec<DecodedSample> {
    let Some(can_frame) = frame.can_frame() else {
        return Vec::new();
    };
    frame
        .signals
        .iter()
        .flatten()
        .filter_map(|signal| {
            let key = SeriesKey {
                bus_id: can_frame.bus_id,
                can_id: can_frame.can_id,
                is_extended: can_frame.is_extended,
                signal_name: signal.name.clone().into_boxed_str(),
            };
            requested.contains(&key).then(|| DecodedSample {
                key,
                timestamp: frame.timestamp,
                value: signal.physical_value,
                unit: signal.unit.clone(),
            })
        })
        .collect()
}

fn parse_timestamp_origin(start_time: &str) -> Option<f64> {
    let time = start_time.rsplit_once('T')?.1;
    let mut parts = time.split(':');
    let hours = parts.next()?.parse::<f64>().ok()?;
    let minutes = parts.next()?.parse::<f64>().ok()?;
    let seconds = parts.next()?.parse::<f64>().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn empty_driver_is_idle_and_ticks_no_frames() {
        let mut driver = PlaybackDriver::default();
        let tick = driver.tick(Instant::now()).unwrap();

        assert!(tick.frames.is_empty());
        assert!(tick.decoded.is_empty());
        assert_eq!(driver.session.load, LoadState::Idle);
    }

    #[test]
    fn dbc_changes_are_reflected_in_project_config() {
        let path =
            std::env::temp_dir().join(format!("canscope_project_dbc_{}.dbc", std::process::id()));
        std::fs::write(
            &path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        let mut driver = PlaybackDriver::default();

        driver.import_dbc(&path).unwrap();
        driver
            .set_channel_dbcs(2, false, vec![path.clone()])
            .unwrap();
        driver
            .set_conflict_policy(DbcConflictPolicy::FirstWins)
            .unwrap();
        let canonical_path = driver.session.dbc.resources[0]
            .path
            .to_string_lossy()
            .into_owned();

        assert_eq!(
            driver.session.project.config.dbc_resources,
            vec![canonical_path.clone()]
        );
        assert_eq!(driver.session.project.config.channel_ids, vec![2]);
        assert_eq!(driver.session.project.config.disabled_channel_ids, vec![2]);
        assert_eq!(
            driver.session.project.config.dbc_bindings,
            vec![DbcBinding {
                bus_id: 2,
                path: canonical_path.clone(),
            }]
        );
        assert_eq!(
            driver.session.project.config.dbc_conflict_policy,
            DbcConflictPolicy::FirstWins
        );
        assert!(driver.session.project.dirty);

        driver.set_channel_dbcs(2, false, Vec::new()).unwrap();
        driver.remove_channel(2).unwrap();
        driver.remove_dbc(&path).unwrap();
        assert!(driver.session.project.config.channel_ids.is_empty());
        assert!(driver.session.project.config.dbc_resources.is_empty());
        assert!(driver.session.project.config.dbc_bindings.is_empty());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn editor_project_updates_preserve_runtime_owned_fields() {
        let mut driver = PlaybackDriver::default();
        driver.session.project.config.dbc_resources = vec!["engine.dbc".into()];
        driver.session.project.config.channel_ids = vec![1];
        let editor = ProjectConfig {
            name: "work".into(),
            dbc_resources: vec!["stale.dbc".into()],
            channel_ids: vec![9],
            ..ProjectConfig::default()
        };

        driver.update_project_editor_fields(&editor);

        assert_eq!(driver.session.project.config.name, "work");
        assert_eq!(
            driver.session.project.config.dbc_resources,
            vec!["engine.dbc"]
        );
        assert_eq!(driver.session.project.config.channel_ids, vec![1]);
        assert!(driver.session.project.dirty);
    }

    #[test]
    fn source_query_applies_logical_channel_mapping_and_pagination() {
        let path = std::env::temp_dir().join(format!(
            "canscope_source_query_{}_a.asc",
            std::process::id()
        ));
        let second_path = std::env::temp_dir().join(format!(
            "canscope_source_query_{}_b.asc",
            std::process::id()
        ));
        let dbc_path =
            std::env::temp_dir().join(format!("canscope_source_query_{}.dbc", std::process::id()));
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_source_query_cache_{}",
            std::process::id()
        ));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(
            b"date Wed Dec 31 10:00:00 2025\n\
              base hex timestamps absolute\n\
              Begin Triggerblock Wed Dec 31 10:00:00 2025\n\
              10.000000 1 100 Rx d 1 AA\n\
              10.100000 1 200 Rx d 1 BB\n\
              10.200000 2 300 Rx d 1 CC\n\
              End Triggerblock\n",
        )
        .unwrap();
        drop(file);
        let mut second_file = std::fs::File::create(&second_path).unwrap();
        second_file
            .write_all(
                b"date Thu Jan 1 11:00:00 2026\n\
                  base hex timestamps absolute\n\
                  Begin Triggerblock Thu Jan 1 11:00:00 2026\n\
                  20.000000 1 400 Rx d 1 DD\n\
                  20.100000 1 500 Rx d 1 EE\n\
                  End Triggerblock\n",
            )
            .unwrap();
        drop(second_file);

        let reader = AscReader::open_with_cache(&path, &cache_dir).unwrap();
        let mut driver = PlaybackDriver::default();
        driver.add_reader(reader, &path).unwrap();
        let second_reader = AscReader::open_with_cache(&second_path, &cache_dir).unwrap();
        driver.add_reader(second_reader, &second_path).unwrap();
        let equivalent_second_path = second_path
            .parent()
            .unwrap()
            .join(".")
            .join(second_path.file_name().unwrap());
        let duplicate_reader =
            AscReader::open_with_cache(&equivalent_second_path, &cache_dir).unwrap();
        driver
            .add_reader(duplicate_reader, &equivalent_second_path)
            .unwrap();
        let playlist = driver.playlist_entries();
        assert_eq!(playlist.len(), 2);
        assert!(playlist[1].current);
        assert_eq!(Path::new(&playlist[1].file_path), second_path.as_path());
        let mut project = ProjectConfig::default();
        project.channel_mappings.push(crate::FileChannelMapping {
            file_path: path.to_string_lossy().into_owned(),
            mappings: vec![crate::SourceChannelMapping {
                source_bus_id: 0,
                logical_bus_id: 3,
            }],
        });
        project.channel_mappings.push(crate::FileChannelMapping {
            file_path: second_path.to_string_lossy().into_owned(),
            mappings: vec![crate::SourceChannelMapping {
                source_bus_id: 0,
                logical_bus_id: 3,
            }],
        });
        driver.set_project(project).unwrap();
        std::fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Value : 0|8@1+ (1,0) [0|255] \"\" ECU\n\
             BO_ 512 Other: 1 ECU\n SG_ Value : 0|8@1+ (1,0) [0|255] \"\" ECU\n\
             BO_ 1024 EngineStatus: 1 ECU\n SG_ Value : 0|8@1+ (1,0) [0|255] \"\" ECU\n",
        )
        .unwrap();
        driver.import_dbc(&dbc_path).unwrap();
        driver
            .set_channel_dbcs(3, true, vec![dbc_path.clone()])
            .unwrap();

        let filter = FrameFilter {
            channel: Some(3),
            ..FrameFilter::default()
        };
        let first = driver.query_frame_page(&filter, 0, 1).unwrap();
        assert_eq!(first.total, 4);
        assert_eq!(first.rows.len(), 1);
        assert_eq!(first.rows[0].frame.can_frame().unwrap().bus_id, 3);
        assert_eq!(first.rows[0].frame.timestamp(), 0.0);
        assert_eq!(first.rows[0].time_origin, 10.0);
        assert_eq!(
            first.rows[0].start_time.as_deref(),
            Some("2025-12-31T10:00:00")
        );
        assert_eq!(first.previous_timestamp, None);

        let second = driver.query_frame_page(&filter, 1, 1).unwrap();
        assert_eq!(second.total, 4);
        assert_eq!(second.rows.len(), 1);
        assert_eq!(
            second
                .previous_frame
                .as_ref()
                .and_then(TraceRecord::can_frame)
                .map(|frame| frame.can_id),
            Some(0x100)
        );
        assert_eq!(second.rows[0].frame.identifier(), 0x200);
        assert!((second.rows[0].frame.timestamp() - 0.1).abs() < 1e-9);
        assert_eq!(second.previous_timestamp, Some(0.0));

        let third = driver.query_frame_page(&filter, 2, 1).unwrap();
        assert_eq!(third.rows[0].frame.identifier(), 0x400);
        assert!((third.rows[0].frame.timestamp() - 0.2).abs() < 1e-9);
        assert!((third.previous_timestamp.unwrap() - 0.1).abs() < 1e-9);
        assert!((third.rows[0].time_origin - 19.8).abs() < 1e-9);
        assert_eq!(
            third.rows[0].start_time.as_deref(),
            Some("2026-01-01T11:00:00")
        );
        assert_eq!(
            crate::format_frame_time(
                third.rows[0].frame.timestamp(),
                None,
                third.rows[0].time_origin,
                crate::FrameTimeFormat::Absolute,
                third.rows[0].start_time.as_deref(),
            ),
            "2026-01-01 11:00:20.000"
        );

        let name_filter = FrameFilter {
            channel: Some(3),
            name: "engine".into(),
            ..FrameFilter::default()
        };
        let first_name_page = driver.query_frame_page(&name_filter, 0, 1).unwrap();
        let second_name_page = driver.query_frame_page(&name_filter, 1, 1).unwrap();
        assert_eq!(first_name_page.total, 2);
        assert_eq!(first_name_page.rows[0].frame.identifier(), 0x100);
        assert_eq!(second_name_page.total, 2);
        assert_eq!(second_name_page.rows[0].frame.identifier(), 0x400);
        assert_eq!(second_name_page.previous_timestamp, Some(0.0));

        let time_filter = FrameFilter {
            channel: Some(3),
            time_start: Some(0.05),
            time_end: Some(0.15),
            ..FrameFilter::default()
        };
        let time_page = driver.query_frame_page(&time_filter, 0, 10).unwrap();
        assert_eq!(time_page.total, 1);
        assert_eq!(time_page.rows[0].frame.identifier(), 0x200);

        let legacy_text_filter = FrameFilter {
            time_text: "0.100000".into(),
            channel_text: "CAN 4".into(),
            can_id: "0x2".into(),
            dlc_text: "1".into(),
            ..FrameFilter::default()
        };
        let text_page = driver.query_frame_page(&legacy_text_filter, 0, 10).unwrap();
        assert_eq!(text_page.total, 1);
        assert_eq!(text_page.rows[0].frame.identifier(), 0x200);

        let query_driver = driver.source_query_snapshot().open_driver().unwrap();
        let snapshot_page = query_driver.query_frame_page(&name_filter, 1, 1).unwrap();
        assert_eq!(snapshot_page.total, second_name_page.total);
        assert_eq!(snapshot_page.rows, second_name_page.rows);
        assert_eq!(
            snapshot_page.previous_timestamp,
            second_name_page.previous_timestamp
        );

        driver.play().unwrap();
        assert!(matches!(
            driver.set_playlist_entry_enabled(0, false),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        assert!(matches!(
            driver.set_channel_dbcs(0, true, Vec::new()),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        assert!(matches!(
            driver.set_conflict_policy(DbcConflictPolicy::FirstWins),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        assert!(matches!(
            driver.remove_channel(0),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        let dbc_path = std::env::temp_dir().join("canscope_dbc_change_while_playing.dbc");
        assert!(matches!(
            driver.import_dbc(&dbc_path),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        assert!(matches!(
            driver.remove_dbc(&dbc_path),
            Err(PlaybackDriverError::PlaylistMustBeStopped)
        ));
        driver.stop();
        driver
            .set_playlist_entry_offsets(0, 0.05, Some(0.15))
            .unwrap();
        assert_eq!(
            driver.session.project.config.playlist.as_ref().unwrap()[0].play_start_offset,
            0.05
        );
        driver.set_playlist_entry_enabled(1, false).unwrap();
        assert_eq!(driver.session.source_meta.enabled_files, 1);
        assert!((driver.session.source_meta.total_duration.unwrap() - 0.1).abs() < 1e-9);
        driver.remove_playlist_entries(&[0, 0, 1]).unwrap();
        assert!(driver.playlist_entries().is_empty());
        assert_eq!(driver.session.load, LoadState::Idle);

        drop(driver);
        std::fs::remove_file(path).ok();
        std::fs::remove_file(second_path).ok();
        std::fs::remove_file(dbc_path).ok();
        std::fs::remove_dir_all(cache_dir).ok();
    }

    #[test]
    fn source_query_exposes_lin_records_without_treating_them_as_can() {
        let path = std::env::temp_dir().join(format!(
            "canscope_source_query_lin_{}.asc",
            std::process::id()
        ));
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_source_query_lin_cache_{}",
            std::process::id()
        ));
        std::fs::write(
            &path,
            b"date Wed Dec 31 10:00:00 2025\n\
              base hex timestamps absolute\n\
              Begin Triggerblock Wed Dec 31 10:00:00 2025\n\
              0.000000 Start of measurement\n\
              0.000000 1 100 Rx d 1 AA\n\
              0.010000 L17 1A Rx 2 00 50 checksum = 00\n\
              0.020000 1 200 Tx d 1 BB\n\
              End Triggerblock\n",
        )
        .unwrap();

        let reader = AscReader::open_with_cache(&path, &cache_dir).unwrap();
        let mut driver = PlaybackDriver::default();
        driver.add_reader(reader, &path).unwrap();

        let page = driver
            .query_frame_page(&FrameFilter::default(), 0, 10)
            .unwrap();
        assert_eq!(page.total, 3);
        assert!(matches!(page.rows[0].frame, TraceRecord::Can(_)));
        let TraceRecord::Lin(lin_frame) = &page.rows[1].frame else {
            panic!("expected LIN record between CAN records");
        };
        assert_eq!(lin_frame.channel, "L17");
        assert_eq!(lin_frame.id, 0x1a);
        assert_eq!(&lin_frame.data[..2], &[0x00, 0x50]);
        assert_eq!(page.rows[1].message_name, None);
        assert!(matches!(page.rows[2].frame, TraceRecord::Can(_)));

        let lin_page = driver
            .query_frame_page(
                &FrameFilter {
                    frame_type: crate::FrameType::Lin,
                    ..FrameFilter::default()
                },
                0,
                10,
            )
            .unwrap();
        assert_eq!(lin_page.total, 1);
        assert!(matches!(lin_page.rows[0].frame, TraceRecord::Lin(_)));

        drop(driver);
        std::fs::remove_file(path).ok();
        std::fs::remove_dir_all(cache_dir).ok();
    }
}
