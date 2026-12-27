use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use canscope_chartdata::SeriesKey;
use canscope_core::{CanFrame, CanFrameStream};
use canscope_parser::{AscReader, ParseError};
use canscope_playback::{
    LoopScope, PlaybackEngine, PlaybackError, PlaybackFrame, PlaybackMode, PlaybackSpeed,
    PlaybackState, PlaylistEngine, PlaylistEntry,
};
use thiserror::Error;

use crate::{
    DbcBinding, DbcConflictPolicy, DbcRegistryError, LoadState, PlaybackSnapshot, PlaybackStatus,
    ProjectConfig, SessionState, SourceChannelMapping, source::AscSource,
};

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
}

pub struct PlaybackDriver {
    pub session: SessionState,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    decode_revision: u64,
}

impl Default for PlaybackDriver {
    fn default() -> Self {
        Self {
            session: SessionState::default(),
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
            decode_revision: 0,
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
        let current_file = path
            .as_ref()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未知文件")
            .to_string();
        self.session.load = LoadState::Indexing {
            indexed_frames: 0,
            current_file,
            current_index: 1,
            total_files: 1,
        };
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
        Ok(())
    }

    pub fn set_chart_signals(&mut self, signals: impl IntoIterator<Item = SeriesKey>) {
        let next: std::collections::BTreeSet<_> = signals.into_iter().collect();
        if self.session.chart_signals != next {
            self.session.chart_signals = next;
            self.session.revision = self.session.revision.saturating_add(1);
        }
    }

    pub fn decode_revision(&self) -> u64 {
        self.decode_revision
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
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
        self.bump_decode_revision();
        Ok(())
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
        self.bump_decode_revision();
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

    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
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
            engine.next_batch_timed(usize::MAX, now)?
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

    fn bump_decode_revision(&mut self) {
        self.decode_revision = self.decode_revision.saturating_add(1);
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
    fn channel_mapping_and_playlist_lifecycle_guards() {
        let path = std::env::temp_dir().join(format!(
            "canscope_channel_mapping_{}_a.asc",
            std::process::id()
        ));
        let second_path = std::env::temp_dir().join(format!(
            "canscope_channel_mapping_{}_b.asc",
            std::process::id()
        ));
        let dbc_path = std::env::temp_dir().join(format!(
            "canscope_channel_mapping_{}.dbc",
            std::process::id()
        ));
        let cache_dir = std::env::temp_dir().join(format!(
            "canscope_channel_mapping_cache_{}",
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
}
