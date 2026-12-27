use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use canscope_app_core::{
    CacheSettings, ChannelBinding, ChartSignalRef, DbcConflictPolicy, DbcResource, FrameRow,
    IndexTaskMessage, LoopScope, PlaybackDriver, PlaybackDriverError, PlaybackFrame, PlaybackMode,
    PlaybackSpeed, PlaybackTick, PlaylistEntrySnapshot, ProjectConfig, SessionSnapshot,
    SourceChannelMapping, start_asc_index_task,
};
use canscope_chartdata::{
    AppendError, ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta,
};
use canscope_core::CanFrame;
use canscope_dbc::{Dbc, DbcMessage};
use parking_lot::RwLock;
use thiserror::Error;

const FRAME_LOG_CHUNK_CAPACITY: usize = 400;
const FRAME_LOG_BYTES_PER_ROW_ESTIMATE: u64 = 256;
const RUNTIME_MANAGED_CHART_BUDGET: u64 = u64::MAX;
const MEMORY_PRESSURE_SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK: u64 = 1024 * 1024 * 1024;
const SYSTEM_MEMORY_PRESSURE_RECOVERY: u64 = 1_200 * 1024 * 1024;
const CACHE_EVICTION_FRACTION: f64 = 0.2;
const TICK_METRICS_LOG_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct TickMetrics {
    driver_tick: Duration,
    append_decoded: Duration,
    frame_log_append: Duration,
    ticks: u64,
    frames: u64,
    last_log: Option<Instant>,
}

impl TickMetrics {
    fn record(
        &mut self,
        driver_tick: Duration,
        append_decoded: Duration,
        frame_log_append: Duration,
        frames: usize,
    ) {
        self.driver_tick += driver_tick;
        self.append_decoded += append_decoded;
        self.frame_log_append += frame_log_append;
        self.ticks += 1;
        self.frames += frames as u64;

        let now = Instant::now();
        let Some(last) = self.last_log else {
            self.last_log = Some(now);
            return;
        };
        if now.duration_since(last) >= TICK_METRICS_LOG_INTERVAL {
            self.log_and_reset();
        }
    }

    fn log_and_reset(&mut self) {
        let ticks = self.ticks.max(1);
        let total_seconds = self.driver_tick.as_secs_f64()
            + self.append_decoded.as_secs_f64()
            + self.frame_log_append.as_secs_f64();
        let frames_per_second = if total_seconds > 0.0 {
            self.frames as f64 / total_seconds
        } else {
            0.0
        };
        tracing::debug!(
            ticks = self.ticks,
            frames = self.frames,
            frames_per_second = format!("{:.0}", frames_per_second),
            avg_driver_tick_us = format!(
                "{:.1}",
                self.driver_tick.as_secs_f64() * 1_000_000.0 / ticks as f64
            ),
            avg_append_decoded_us = format!(
                "{:.1}",
                self.append_decoded.as_secs_f64() * 1_000_000.0 / ticks as f64
            ),
            avg_frame_log_us = format!(
                "{:.1}",
                self.frame_log_append.as_secs_f64() * 1_000_000.0 / ticks as f64
            ),
            "playback tick phase timing"
        );
        self.driver_tick = Duration::ZERO;
        self.append_decoded = Duration::ZERO;
        self.frame_log_append = Duration::ZERO;
        self.ticks = 0;
        self.frames = 0;
        self.last_log = Some(Instant::now());
    }
}

fn trace_record_is_error(record: &canscope_core::TraceRecord) -> bool {
    matches!(record, canscope_core::TraceRecord::Can(frame) if frame.is_error)
}

pub struct SessionRuntime {
    pub store: Arc<RwLock<ChartDataStore>>,
    driver: PlaybackDriver,
    signals: Vec<ChartSignalRef>,
    pending_index: Option<PendingIndex>,
    queued_indices: VecDeque<(std::path::PathBuf, std::path::PathBuf)>,
    index_loaded_files: u64,
    index_total_files: u64,
    last_appended_timestamp: Option<f64>,
    chartdata_resume_floor: Option<f64>,
    frame_log: FrameLog,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
    project_loading: bool,
    project_seek_after_index: Option<f64>,
    cache_full_policy: CacheFullPolicy,
    cache_limit_bytes: u64,
    memory_limit_mb: Option<u32>,
    memory_pressure_active: bool,
    last_memory_pressure_sample: Option<Instant>,
    tick_metrics: TickMetrics,
}

struct PreparedDecodedBatch {
    samples: Vec<(SeriesKey, Vec<(f64, f32)>)>,
    clear_store: bool,
    clear_resume_floor: bool,
    last_timestamp: f64,
}

#[derive(Clone)]
pub struct FrameLog {
    chunks: VecDeque<Arc<FrameLogChunk>>,
    first_offset: usize,
    len: usize,
    received_count: u64,
    transmitted_count: u64,
    error_count: u64,
    next_sequence: u64,
    last_appended_timestamp: Option<f64>,
    #[cfg(test)]
    test_limit: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CacheFullPolicy {
    #[default]
    EvictOldest,
    ClearAll,
    StopMeasurement,
}

impl CacheFullPolicy {
    fn from_setting(value: &str) -> Self {
        match value {
            "clear-all" => Self::ClearAll,
            "stop-measurement" => Self::StopMeasurement,
            _ => Self::EvictOldest,
        }
    }
}

impl Default for FrameLog {
    fn default() -> Self {
        Self {
            chunks: VecDeque::new(),
            first_offset: 0,
            len: 0,
            received_count: 0,
            transmitted_count: 0,
            error_count: 0,
            next_sequence: 0,
            last_appended_timestamp: None,
            #[cfg(test)]
            test_limit: None,
        }
    }
}

struct FrameLogChunk {
    rows: Vec<(u64, FrameRow)>,
}

impl FrameLog {
    pub fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn monitor_counts(&self) -> (u64, u64, u64) {
        (
            self.received_count,
            self.transmitted_count,
            self.error_count,
        )
    }

    pub(crate) fn estimated_memory_bytes(&self) -> u64 {
        (self.len as u64).saturating_mul(FRAME_LOG_BYTES_PER_ROW_ESTIMATE)
    }

    pub fn first_sequence(&self) -> u64 {
        self.chunks
            .front()
            .and_then(|chunk| chunk.rows.get(self.first_offset))
            .map_or(self.next_sequence, |(sequence, _)| *sequence)
    }

    pub fn next_sequence(&self) -> u64 {
        self.next_sequence
    }

    #[cfg(test)]
    fn set_limit(&mut self, limit: usize) {
        let limit = limit.max(1);
        self.test_limit = Some(limit);
        while self.len > limit {
            self.evict_oldest();
        }
    }

    pub fn row(&self, sequence: u64) -> Option<&FrameRow> {
        let offset = sequence.checked_sub(self.first_sequence())?;
        if offset >= self.len as u64 {
            return None;
        }

        let mut left = 0;
        let mut right = self.chunks.len();
        while left < right {
            let middle = left + (right - left) / 2;
            let chunk_start = self.chunks.get(middle)?.rows.first()?.0;
            if chunk_start <= sequence {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        let chunk = self.chunks.get(left.checked_sub(1)?)?;
        let chunk_offset = sequence.checked_sub(chunk.rows.first()?.0)? as usize;
        chunk.rows.get(chunk_offset).map(|(_, row)| row)
    }

    #[cfg(test)]
    pub fn append_test_row(&mut self, row: FrameRow) {
        self.append_row(row);
    }

    pub(crate) fn append_benchmark_row(&mut self, row: FrameRow) {
        self.append_row(row);
    }

    fn append(&mut self, frame: &PlaybackFrame, driver: &PlaybackDriver) {
        let (time_origin, start_time) = driver.frame_time_context(frame);
        self.append_row(FrameRow {
            frame: frame.record.clone(),
            message_name: frame.message_name.clone(),
            time_origin,
            start_time,
            previous_timestamp: None,
        });
    }

    fn append_batch(&mut self, frames: &[PlaybackFrame], driver: &PlaybackDriver) {
        for frame in frames {
            self.append(frame, driver);
        }
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.first_offset = 0;
        self.len = 0;
        self.received_count = 0;
        self.transmitted_count = 0;
        self.error_count = 0;
        self.last_appended_timestamp = None;
    }

    fn append_row(&mut self, mut row: FrameRow) {
        #[cfg(test)]
        if self.test_limit.is_some_and(|limit| self.len >= limit) {
            self.evict_oldest();
        }
        self.update_monitor_counts(row.frame.is_tx(), trace_record_is_error(&row.frame), true);
        row.previous_timestamp = self.last_appended_timestamp;
        self.last_appended_timestamp = Some(row.frame.timestamp());

        let sequence = self.next_sequence;
        if let Some(chunk) = self
            .chunks
            .back_mut()
            .and_then(Arc::get_mut)
            .filter(|chunk| chunk.rows.len() < FRAME_LOG_CHUNK_CAPACITY)
        {
            chunk.rows.push((sequence, row));
        } else {
            self.chunks.push_back(Arc::new(FrameLogChunk {
                rows: vec![(sequence, row)],
            }));
        }
        self.len += 1;
        self.next_sequence = self.next_sequence.saturating_add(1);
    }

    fn evict_oldest(&mut self) {
        if let Some((_, row)) = self
            .chunks
            .front()
            .and_then(|chunk| chunk.rows.get(self.first_offset))
        {
            let is_tx = row.frame.is_tx();
            let is_error = trace_record_is_error(&row.frame);
            self.update_monitor_counts(is_tx, is_error, false);
        }
        self.first_offset += 1;
        self.len -= 1;
        if self
            .chunks
            .front()
            .is_some_and(|chunk| self.first_offset == chunk.rows.len())
        {
            self.chunks.pop_front();
            self.first_offset = 0;
        }
    }

    fn evict_oldest_count(&mut self, count: usize) {
        for _ in 0..count.min(self.len) {
            self.evict_oldest();
        }
    }

    fn update_monitor_counts(&mut self, is_tx: bool, is_error: bool, add: bool) {
        let update = |count: &mut u64| {
            if add {
                *count = count.saturating_add(1);
            } else {
                *count = count.saturating_sub(1);
            }
        };
        if is_tx {
            update(&mut self.transmitted_count);
        } else {
            update(&mut self.received_count);
        }
        if is_error {
            update(&mut self.error_count);
        }
    }

    #[cfg(test)]
    pub fn clear_test_rows(&mut self) {
        self.clear();
    }

    #[cfg(test)]
    pub fn set_limit_test(&mut self, limit: usize) {
        self.set_limit(limit);
    }
}

struct PendingIndex {
    path: std::path::PathBuf,
    receiver: Receiver<IndexTaskMessage>,
    worker: JoinHandle<()>,
}

#[derive(Debug, Error)]
pub enum SessionRuntimeError {
    #[error(transparent)]
    Playback(#[from] PlaybackDriverError),
    #[error(transparent)]
    ChartData(#[from] AppendError),
    #[error("ASC indexing worker panicked")]
    IndexWorkerPanicked,
    #[error("ASC indexing worker disconnected before reporting a result")]
    IndexWorkerDisconnected,
    #[error("cannot replace the project while source indexing is in progress")]
    ProjectLoadBusy,
    #[error("cannot replace the project while playback is running")]
    ProjectLoadWhilePlaying,
    #[error("project DBC was not parsed in the background: {0}")]
    ProjectDbcNotParsed(PathBuf),
    #[error("failed to sample {metric} for memory pressure: {message}")]
    MemoryPressure {
        metric: &'static str,
        message: String,
    },
}

impl Default for SessionRuntime {
    fn default() -> Self {
        Self {
            store: Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
                RUNTIME_MANAGED_CHART_BUDGET,
            )))),
            driver: PlaybackDriver::default(),
            signals: Vec::new(),
            pending_index: None,
            queued_indices: VecDeque::new(),
            index_loaded_files: 0,
            index_total_files: 0,
            last_appended_timestamp: None,
            chartdata_resume_floor: None,
            frame_log: FrameLog::default(),
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
            project_loading: false,
            project_seek_after_index: None,
            cache_full_policy: CacheFullPolicy::default(),
            cache_limit_bytes: 512 * 1024 * 1024,
            memory_limit_mb: None,
            memory_pressure_active: false,
            last_memory_pressure_sample: None,
            tick_metrics: TickMetrics::default(),
        }
    }
}

impl SessionRuntime {
    fn index_file_name(path: &Path) -> String {
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未知文件")
            .to_string()
    }

    fn refresh_index_load_state(&mut self, indexed_frames: u64) {
        if let Some(pending) = &self.pending_index {
            if self.index_total_files == 0 {
                self.index_total_files =
                    self.index_loaded_files + 1 + self.queued_indices.len() as u64;
            }
            self.driver.session.load = canscope_app_core::LoadState::Indexing {
                indexed_frames,
                current_file: Self::index_file_name(&pending.path),
                current_index: self.index_loaded_files + 1,
                total_files: self.index_total_files,
            };
        }
    }

    pub fn begin_add_asc(&mut self, path: impl AsRef<Path>, cache_dir: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
        if self.pending_index.is_none() && self.queued_indices.is_empty() {
            self.index_loaded_files = 0;
            self.index_total_files = 0;
        }
        if self.driver.focus_source_path(&path) {
            return;
        }
        let normalized_path = canonical_or_original(&path);
        if self
            .pending_index
            .as_ref()
            .is_some_and(|pending| canonical_or_original(&pending.path) == normalized_path)
            || self
                .queued_indices
                .iter()
                .any(|(queued_path, _)| canonical_or_original(queued_path) == normalized_path)
        {
            return;
        }
        let cache_dir = cache_dir.as_ref().to_path_buf();
        if self.pending_index.is_some() {
            self.queued_indices.push_back((path, cache_dir));
            self.index_total_files = self.index_loaded_files + 1 + self.queued_indices.len() as u64;
            self.refresh_index_load_state(0);
            return;
        }
        self.start_index_task(path, cache_dir);
    }

    pub fn begin_add_ascs(
        &mut self,
        paths: impl IntoIterator<Item = std::path::PathBuf>,
        cache_dir: impl AsRef<Path>,
    ) {
        let cache_dir = cache_dir.as_ref().to_path_buf();
        self.index_loaded_files = 0;
        self.index_total_files = 0;
        for path in paths {
            self.begin_add_asc(path, &cache_dir);
        }
    }

    pub fn load_project(
        &mut self,
        mut project: ProjectConfig,
        project_path: &Path,
        cache_dir: impl AsRef<Path>,
        parsed_dbcs: Vec<(PathBuf, Dbc)>,
    ) -> Result<(), SessionRuntimeError> {
        if self.pending_index.is_some() || !self.queued_indices.is_empty() {
            return Err(SessionRuntimeError::ProjectLoadBusy);
        }
        if self.driver.session.playback.state == canscope_app_core::PlaybackStatus::Playing {
            return Err(SessionRuntimeError::ProjectLoadWhilePlaying);
        }

        project.normalize();
        let project_parent = project_path.parent().unwrap_or_else(|| Path::new("."));
        let resolved_dbc_resources = project
            .dbc_resources
            .iter()
            .map(|path| resolve_project_path(project_parent, path))
            .collect::<Vec<_>>();
        let resolved_bindings = project
            .dbc_bindings
            .iter()
            .map(|binding| {
                (
                    binding.bus_id,
                    resolve_project_path(project_parent, &binding.path),
                )
            })
            .collect::<Vec<_>>();

        let mut driver = PlaybackDriver::default();
        driver.set_conflict_policy(project.dbc_conflict_policy)?;
        let parsed_dbcs = parsed_dbcs.into_iter().collect::<HashMap<_, _>>();
        for path in &resolved_dbc_resources {
            if path.is_file() {
                let dbc = parsed_dbcs
                    .get(path)
                    .cloned()
                    .ok_or_else(|| SessionRuntimeError::ProjectDbcNotParsed(path.clone()))?;
                driver.import_parsed_dbc(path, dbc)?;
            } else {
                tracing::warn!(path = %path.display(), "project DBC resource is missing");
            }
        }

        let loaded_dbc_paths = driver
            .session
            .dbc
            .resources
            .iter()
            .map(|resource| resource.path.clone())
            .collect::<std::collections::BTreeSet<_>>();
        project.dbc_resources = resolved_dbc_resources
            .iter()
            .filter(|path| loaded_dbc_paths.contains(*path))
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        project.dbc_bindings = resolved_bindings
            .iter()
            .filter(|(_, path)| loaded_dbc_paths.contains(path))
            .map(|(bus_id, path)| canscope_app_core::DbcBinding {
                bus_id: *bus_id,
                path: path.to_string_lossy().into_owned(),
            })
            .collect();

        let mut channels = project.channel_ids.clone();
        channels.extend(project.disabled_channel_ids.iter().copied());
        channels.extend(project.dbc_bindings.iter().map(|binding| binding.bus_id));
        channels.sort_unstable();
        channels.dedup();
        for bus_id in channels {
            let paths = project
                .dbc_bindings
                .iter()
                .filter(|binding| binding.bus_id == bus_id)
                .map(|binding| PathBuf::from(&binding.path))
                .collect();
            driver.set_channel_dbcs(
                bus_id,
                !project.disabled_channel_ids.contains(&bus_id),
                paths,
            )?;
        }

        let mut trace_paths = Vec::new();
        if let Some(playlist) = &mut project.playlist {
            for entry in playlist.iter_mut() {
                let path = resolve_project_path(project_parent, &entry.file_path);
                entry.file_path = path.to_string_lossy().into_owned();
                if path.is_file() {
                    trace_paths.push(path);
                } else {
                    tracing::warn!(path = %path.display(), "project playlist source is missing");
                }
            }
            playlist.retain(|entry| Path::new(&entry.file_path).is_file());
        }
        for mapping in &mut project.channel_mappings {
            let path = resolve_project_path(project_parent, &mapping.file_path);
            mapping.file_path = path.to_string_lossy().into_owned();
        }
        driver.session.project.config = project.clone();
        driver.session.project.path = Some(project_path.to_path_buf());
        driver.session.project.dirty = false;
        driver.session.filter = canscope_app_core::FrameFilter {
            can_id: project.filters.can_id.clone(),
            time_start: project.filters.time_start.parse().ok(),
            time_end: project.filters.time_end.parse().ok(),
            ..canscope_app_core::FrameFilter::default()
        };

        let signals = project
            .chart_signals
            .iter()
            .filter_map(|saved| {
                let key = SeriesKey {
                    bus_id: saved.bus_id,
                    can_id: saved.can_id,
                    is_extended: saved.is_extended,
                    signal_name: saved.signal_name.clone().into_boxed_str(),
                };
                driver
                    .session
                    .dbc
                    .chart_signals(saved.bus_id)
                    .into_iter()
                    .find(|signal| signal.key == key)
            })
            .collect::<Vec<_>>();
        driver.set_chart_signals(signals.iter().map(|signal| signal.key.clone()));

        self.store.write().clear();
        self.frame_log.clear();
        self.driver = driver;
        self.signals.clear();
        self.last_appended_timestamp = None;
        self.chartdata_resume_floor = None;
        self.playback_mode = PlaybackMode::Continuous;
        self.loop_scope = LoopScope::All;
        self.project_loading = !trace_paths.is_empty();
        self.project_seek_after_index = self.project_loading.then_some(project.last_position);
        self.set_signals(signals)?;
        self.begin_add_ascs(trace_paths, cache_dir);
        if !self.project_loading {
            self.finish_project_load()?;
        }
        Ok(())
    }

    fn finish_project_load(&mut self) -> Result<(), SessionRuntimeError> {
        if !self.project_loading {
            return Ok(());
        }
        self.project_loading = false;
        if let Some(timestamp) = self.project_seek_after_index.take()
            && self.driver.session.engine.is_some()
        {
            self.driver.seek_to(timestamp)?;
        }
        self.driver.session.project.dirty = false;
        self.driver.session.revision = self.driver.session.revision.saturating_add(1);
        Ok(())
    }

    fn start_index_task(&mut self, path: std::path::PathBuf, cache_dir: std::path::PathBuf) {
        let (receiver, worker) = start_asc_index_task(path.clone(), cache_dir);
        if self.index_total_files == 0 {
            self.index_total_files = self.index_loaded_files + 1;
        }
        self.driver.session.load = canscope_app_core::LoadState::Indexing {
            indexed_frames: 0,
            current_file: Self::index_file_name(&path),
            current_index: self.index_loaded_files + 1,
            total_files: self.index_total_files,
        };
        self.pending_index = Some(PendingIndex {
            path,
            receiver,
            worker,
        });
    }

    fn start_queued_index(&mut self) {
        while self.pending_index.is_none()
            && let Some((path, cache_dir)) = self.queued_indices.pop_front()
        {
            if self.driver.focus_source_path(&path) {
                continue;
            }
            self.start_index_task(path, cache_dir);
            return;
        }
    }

    pub fn poll_index_task(&mut self) -> Result<bool, SessionRuntimeError> {
        let Some(pending) = &self.pending_index else {
            return Ok(false);
        };
        loop {
            match pending.receiver.try_recv() {
                Ok(IndexTaskMessage::Progress { indexed_frames }) => {
                    let pending_path = pending.path.clone();
                    if self.index_total_files == 0 {
                        self.index_total_files =
                            self.index_loaded_files + 1 + self.queued_indices.len() as u64;
                    }
                    self.driver.session.load = canscope_app_core::LoadState::Indexing {
                        indexed_frames,
                        current_file: Self::index_file_name(&pending_path),
                        current_index: self.index_loaded_files + 1,
                        total_files: self.index_total_files,
                    };
                }
                Ok(IndexTaskMessage::Complete(result)) => {
                    let pending = self.pending_index.take().expect("pending task exists");
                    if pending.worker.join().is_err() {
                        self.index_loaded_files = self.index_loaded_files.saturating_add(1);
                        self.driver.session.load = canscope_app_core::LoadState::Error {
                            message: "ASC index worker panicked".into(),
                        };
                        return Err(SessionRuntimeError::IndexWorkerPanicked);
                    }
                    match *result {
                        Ok(reader) => {
                            self.index_loaded_files = self.index_loaded_files.saturating_add(1);
                            let result = self.driver.add_reader(reader, pending.path);
                            self.start_queued_index();
                            result?;
                            if self.pending_index.is_none() {
                                self.finish_project_load()?;
                            }
                            return Ok(true);
                        }
                        Err(error) => {
                            self.index_loaded_files = self.index_loaded_files.saturating_add(1);
                            self.driver.session.load = canscope_app_core::LoadState::Error {
                                message: error.to_string(),
                            };
                            self.start_queued_index();
                            if self.pending_index.is_none() {
                                self.finish_project_load()?;
                            }
                            return Err(PlaybackDriverError::from(error).into());
                        }
                    }
                }
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => {
                    let pending = self.pending_index.take().expect("pending task exists");
                    if pending.worker.join().is_err() {
                        self.index_loaded_files = self.index_loaded_files.saturating_add(1);
                        self.driver.session.load = canscope_app_core::LoadState::Error {
                            message: "ASC index worker panicked".into(),
                        };
                        return Err(SessionRuntimeError::IndexWorkerPanicked);
                    }
                    self.index_loaded_files = self.index_loaded_files.saturating_add(1);
                    self.driver.session.load = canscope_app_core::LoadState::Error {
                        message: "ASC index worker disconnected before reporting a result".into(),
                    };
                    self.start_queued_index();
                    if self.pending_index.is_none() {
                        self.finish_project_load()?;
                    }
                    return Err(SessionRuntimeError::IndexWorkerDisconnected);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn import_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), SessionRuntimeError> {
        self.driver.import_dbc(path)?;
        Ok(())
    }

    pub fn import_parsed_dbc(
        &mut self,
        path: impl AsRef<Path>,
        dbc: Dbc,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.import_parsed_dbc(path, dbc)?;
        Ok(())
    }

    pub fn remove_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), SessionRuntimeError> {
        self.driver.remove_dbc(path)?;
        Ok(())
    }

    pub fn bind_dbc(
        &mut self,
        bus_id: u8,
        enabled: bool,
        paths: Vec<std::path::PathBuf>,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.set_channel_dbcs(bus_id, enabled, paths)?;
        Ok(())
    }

    pub fn remove_channel(&mut self, bus_id: u8) -> Result<(), SessionRuntimeError> {
        self.driver.remove_channel(bus_id)?;
        Ok(())
    }

    pub fn set_conflict_policy(
        &mut self,
        policy: DbcConflictPolicy,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.set_conflict_policy(policy)?;
        Ok(())
    }

    pub fn set_signals(&mut self, signals: Vec<ChartSignalRef>) -> Result<(), SessionRuntimeError> {
        self.driver
            .set_chart_signals(signals.iter().map(|signal| signal.key.clone()));
        for signal in &signals {
            self.store.read().register(
                signal.key.clone(),
                SeriesMeta {
                    unit: signal.unit.clone().into_boxed_str(),
                    physical_min: None,
                    physical_max: None,
                    precision: Precision::F32,
                },
            )?;
        }
        self.signals = signals;
        Ok(())
    }

    pub fn signals(&self) -> &[ChartSignalRef] {
        &self.signals
    }

    pub fn dbc_signal_groups(&self, bus_id: u8) -> Vec<canscope_app_core::DbcSignalGroup> {
        self.driver.session.dbc.bound_signal_groups(bus_id)
    }

    pub fn dbc_network_messages(&self) -> Vec<canscope_app_core::DbcNetworkMessage> {
        self.driver.session.dbc.network_messages()
    }

    pub fn dbc_resource_messages(&self) -> HashMap<PathBuf, &[DbcMessage]> {
        self.driver
            .session
            .dbc
            .resources
            .iter()
            .filter_map(|resource| {
                self.driver
                    .session
                    .dbc
                    .resource_messages(&resource.path)
                    .map(|messages| (resource.path.clone(), messages))
            })
            .collect()
    }

    pub fn dbc_resource_nodes(&self) -> HashMap<PathBuf, &[String]> {
        self.driver
            .session
            .dbc
            .resources
            .iter()
            .filter_map(|resource| {
                self.driver
                    .session
                    .dbc
                    .resource_nodes(&resource.path)
                    .map(|nodes| (resource.path.clone(), nodes))
            })
            .collect()
    }

    pub fn dbc_signals(&self, bus_id: u8) -> Vec<ChartSignalRef> {
        self.driver.session.dbc.chart_signals(bus_id)
    }

    pub fn dbc_resources(&self) -> Vec<DbcResource> {
        self.driver.session.dbc.resources.clone()
    }

    pub fn channel_bindings(&self) -> Vec<ChannelBinding> {
        self.driver.session.dbc.channels.clone()
    }

    pub fn dbc_revision(&self) -> u64 {
        self.driver.session.dbc.revision
    }

    pub fn dbc_conflict_policy(&self) -> DbcConflictPolicy {
        self.driver.session.dbc.conflict
    }

    pub fn select_signals(
        &mut self,
        signals: Vec<ChartSignalRef>,
    ) -> Result<(), SessionRuntimeError> {
        self.set_signals(signals)
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        self.driver.session.snapshot()
    }

    pub fn decode_revision(&self) -> u64 {
        self.driver.decode_revision()
    }

    pub fn playlist_entries(&self) -> Vec<PlaylistEntrySnapshot> {
        self.driver.playlist_entries()
    }

    pub fn set_playlist_entry_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.set_playlist_entry_enabled(index, enabled)?;
        Ok(())
    }

    pub fn set_playlist_entry_offsets(
        &mut self,
        index: usize,
        start: f64,
        end: Option<f64>,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.set_playlist_entry_offsets(index, start, end)?;
        Ok(())
    }

    pub fn remove_playlist_entries(
        &mut self,
        indices: &[usize],
    ) -> Result<(), SessionRuntimeError> {
        self.driver.remove_playlist_entries(indices)?;
        Ok(())
    }

    pub fn reorder_playlist_entry(
        &mut self,
        from: usize,
        to: usize,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.reorder_playlist_entry(from, to)?;
        Ok(())
    }

    pub fn set_file_channel_mapping(
        &mut self,
        file_path: &str,
        mappings: Vec<SourceChannelMapping>,
    ) -> Result<(), SessionRuntimeError> {
        self.driver.set_file_channel_mapping(file_path, mappings)?;
        Ok(())
    }

    pub fn frame_log(&self) -> &FrameLog {
        &self.frame_log
    }

    pub fn cache_limit_bytes(&self) -> u64 {
        self.cache_limit_bytes
    }

    pub fn cache_used_bytes(&self) -> u64 {
        let info = self.store.read().session_info();
        info.raw_bytes
            .saturating_add(info.lod_bytes)
            .saturating_add(self.frame_log.estimated_memory_bytes())
    }

    fn cache_budget_requires_action(&self) -> bool {
        let used = self.cache_used_bytes();
        used > self.cache_limit_bytes
            || (used == self.cache_limit_bytes
                && matches!(self.cache_full_policy, CacheFullPolicy::StopMeasurement))
    }

    pub fn poll_memory_pressure(&mut self, now: Instant) -> Result<(), SessionRuntimeError> {
        if self.cache_budget_requires_action() {
            return self.enforce_cache_budget();
        }
        if self.memory_pressure(now)? == Some(true) {
            self.apply_memory_pressure_policy()?;
        }
        Ok(())
    }

    pub fn enforce_cache_budget(&mut self) -> Result<(), SessionRuntimeError> {
        while self.cache_budget_requires_action() {
            let used_before = self.cache_used_bytes();
            self.apply_memory_pressure_policy()?;
            if self.cache_used_bytes() >= used_before {
                break;
            }
        }
        Ok(())
    }

    pub fn clear_frame_log(&mut self) {
        self.frame_log.clear();
    }

    pub fn configure_cache(&mut self, settings: &CacheSettings) {
        let budget = settings.memory_limit_mb.map_or_else(
            || MemoryBudget::default_budget().total_limit_bytes,
            |limit| u64::from(limit.max(16)).saturating_mul(1024 * 1024),
        );
        self.cache_full_policy = CacheFullPolicy::from_setting(&settings.full_policy);
        self.cache_limit_bytes = budget;
        self.memory_limit_mb = settings.memory_limit_mb;
        self.memory_pressure_active = false;
        self.last_memory_pressure_sample = None;
    }

    fn memory_pressure(&mut self, now: Instant) -> Result<Option<bool>, SessionRuntimeError> {
        if self.last_memory_pressure_sample.is_some_and(|last| {
            now.saturating_duration_since(last) < MEMORY_PRESSURE_SAMPLE_INTERVAL
        }) {
            return Ok(None);
        }
        self.last_memory_pressure_sample = Some(now);

        let available = canscope_chartdata::available_system_memory_bytes()
            .map_err(|message| SessionRuntimeError::MemoryPressure {
                metric: "available system memory",
                message,
            })?
            .ok_or_else(|| SessionRuntimeError::MemoryPressure {
                metric: "available system memory",
                message: "measurement unavailable".into(),
            })?;
        if self.memory_limit_mb.is_none() {
            self.cache_limit_bytes =
                MemoryBudget::from_available_memory(available).total_limit_bytes;
        }
        Ok(Some(self.update_memory_pressure_state(
            available,
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_RECOVERY,
        )))
    }

    fn update_memory_pressure_state(
        &mut self,
        measured_bytes: u64,
        trigger_bytes: u64,
        recovery_bytes: u64,
    ) -> bool {
        self.memory_pressure_active = if self.memory_pressure_active {
            measured_bytes <= recovery_bytes
        } else {
            measured_bytes < trigger_bytes
        };
        self.memory_pressure_active
    }

    pub fn decode_frame_signals(
        &self,
        frame: &CanFrame,
    ) -> Result<Vec<canscope_app_core::DecodedSignal>, SessionRuntimeError> {
        Ok(self.driver.decode_frame_signals(frame)?)
    }

    pub fn project_config(&self) -> &ProjectConfig {
        &self.driver.session.project.config
    }

    #[cfg(test)]
    fn set_project(&mut self, project: ProjectConfig) -> Result<(), SessionRuntimeError> {
        self.driver.set_project(project)?;
        Ok(())
    }

    pub fn update_project_editor_fields(&mut self, project: &ProjectConfig) {
        self.driver.update_project_editor_fields(project);
    }

    pub fn mark_project_saved(&mut self, path: std::path::PathBuf, project: ProjectConfig) {
        self.driver.session.project.config = project;
        self.driver.session.project.path = Some(path);
        self.driver.session.project.dirty = false;
        self.driver.session.revision = self.driver.session.revision.saturating_add(1);
    }

    pub fn latest_timestamp(&self) -> Option<f64> {
        self.driver.session.playback.current_time
    }

    pub fn play(&mut self) -> Result<(), SessionRuntimeError> {
        if self.driver.session.playback.state == canscope_app_core::PlaybackStatus::Stopped {
            self.store.read().clear();
            self.register_selected_signals()?;
            self.last_appended_timestamp = None;
            self.chartdata_resume_floor = None;
            self.frame_log.clear();
        }
        self.driver.play()?;
        Ok(())
    }

    pub fn pause(&mut self) {
        self.driver.pause();
    }

    pub fn stop(&mut self) {
        self.driver.stop();
    }

    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.driver.set_speed(speed);
    }

    pub fn set_loop(&mut self, enabled: bool) {
        self.driver.set_loop(enabled);
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) {
        self.playback_mode = mode;
        self.driver.set_playback_mode(mode);
    }

    pub fn set_loop_scope(&mut self, scope: LoopScope) {
        self.loop_scope = scope;
        self.driver.set_loop_scope(scope);
    }

    pub fn playback_mode(&self) -> PlaybackMode {
        self.playback_mode
    }

    pub fn loop_scope(&self) -> LoopScope {
        self.loop_scope
    }

    pub fn step_forward(&mut self) -> Result<Option<PlaybackTick>, SessionRuntimeError> {
        let Some(tick) = self.driver.step_forward()? else {
            return Ok(None);
        };
        self.append_step_tick(&tick)?;
        Ok(Some(tick))
    }

    pub fn step_back(&mut self) -> Result<Option<PlaybackTick>, SessionRuntimeError> {
        let Some(tick) = self.driver.step_back()? else {
            return Ok(None);
        };
        self.append_step_tick(&tick)?;
        Ok(Some(tick))
    }

    #[allow(dead_code)]
    pub fn seek_to(&mut self, timestamp: f64) -> Result<(), SessionRuntimeError> {
        self.driver.seek_to(timestamp)?;
        self.store.read().clear();
        self.register_selected_signals()?;
        self.last_appended_timestamp = None;
        self.chartdata_resume_floor = None;
        self.frame_log.clear();
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) -> Result<PlaybackTick, SessionRuntimeError> {
        if self.cache_budget_requires_action() {
            self.enforce_cache_budget()?;
            if self.cache_budget_requires_action() {
                self.driver.stop();
                tracing::warn!(
                    cache_used_bytes = self.cache_used_bytes(),
                    cache_budget_bytes = self.cache_limit_bytes,
                    "playback stopped because the cache budget remains exhausted"
                );
                return Ok(PlaybackTick::default());
            }
            if self.driver.session.playback.state != canscope_app_core::PlaybackStatus::Playing {
                return Ok(PlaybackTick::default());
            }
        }
        let driver_started = Instant::now();
        let tick = self.driver.tick(now)?;
        let driver_elapsed = driver_started.elapsed();
        let frames = tick.frames.len();
        self.append_tick(&tick, driver_elapsed, frames)?;
        Ok(tick)
    }

    fn append_tick(
        &mut self,
        tick: &PlaybackTick,
        driver_elapsed: Duration,
        frames: usize,
    ) -> Result<(), SessionRuntimeError> {
        let mut prepared = self.prepare_decoded(&tick.decoded);
        if !self.ensure_batch_fits(tick.frames.len(), &tick.decoded, &mut prepared)? {
            self.tick_metrics
                .record(driver_elapsed, Duration::ZERO, Duration::ZERO, frames);
            return Ok(());
        }

        let decoded_started = Instant::now();
        self.append_prepared_decoded(prepared)?;
        let decoded_elapsed = decoded_started.elapsed();

        let frame_log_started = Instant::now();
        self.frame_log.append_batch(&tick.frames, &self.driver);
        let frame_log_elapsed = frame_log_started.elapsed();

        self.apply_cache_full_policy()?;
        self.tick_metrics
            .record(driver_elapsed, decoded_elapsed, frame_log_elapsed, frames);
        Ok(())
    }

    fn append_step_tick(&mut self, tick: &PlaybackTick) -> Result<(), SessionRuntimeError> {
        let mut prepared = None;
        if !self.ensure_batch_fits(tick.frames.len(), &[], &mut prepared)? {
            return Ok(());
        }
        if let Some(last_appended) = self.last_appended_timestamp
            && let Some(step_timestamp) = tick.decoded.last().map(|sample| sample.timestamp)
        {
            if step_timestamp < last_appended {
                self.chartdata_resume_floor = Some(last_appended);
            } else if self.chartdata_resume_floor.is_some() {
                self.chartdata_resume_floor = None;
            }
        }
        self.frame_log.append_batch(&tick.frames, &self.driver);
        self.apply_cache_full_policy()
    }

    fn apply_cache_full_policy(&mut self) -> Result<(), SessionRuntimeError> {
        self.poll_memory_pressure(Instant::now())
    }

    fn apply_memory_pressure_policy(&mut self) -> Result<(), SessionRuntimeError> {
        match self.cache_full_policy {
            CacheFullPolicy::EvictOldest => {
                self.store
                    .read()
                    .evict_oldest_fraction(CACHE_EVICTION_FRACTION);
                let trace_count = ((self.frame_log.len as f64 * CACHE_EVICTION_FRACTION).ceil()
                    as usize)
                    .max(usize::from(self.frame_log.len > 0));
                self.frame_log.evict_oldest_count(trace_count);
            }
            CacheFullPolicy::ClearAll => {
                self.store.read().clear();
                self.register_selected_signals()?;
                self.frame_log.clear();
                self.last_appended_timestamp = None;
                self.chartdata_resume_floor = None;
            }
            CacheFullPolicy::StopMeasurement => self.driver.stop(),
        }
        Ok(())
    }

    fn ensure_batch_fits(
        &mut self,
        frame_count: usize,
        decoded: &[canscope_app_core::DecodedSample],
        prepared: &mut Option<PreparedDecodedBatch>,
    ) -> Result<bool, SessionRuntimeError> {
        loop {
            let projected_usage = self.projected_cache_usage(frame_count, prepared.as_ref())?;
            if projected_usage <= self.cache_limit_bytes {
                return Ok(true);
            }

            let decoded_sample_count = prepared.as_ref().map_or(0, |batch| {
                batch.samples.iter().map(|(_, samples)| samples.len()).sum()
            });
            match self.cache_full_policy {
                CacheFullPolicy::StopMeasurement => {}
                CacheFullPolicy::EvictOldest | CacheFullPolicy::ClearAll => {
                    self.apply_memory_pressure_policy()?;
                    *prepared = self.prepare_decoded(decoded);
                    let next_usage = self.projected_cache_usage(frame_count, prepared.as_ref())?;
                    if next_usage < projected_usage {
                        continue;
                    }
                }
            }

            self.driver.stop();
            tracing::warn!(
                frames = frame_count,
                decoded_samples = decoded_sample_count,
                projected_cache_bytes = projected_usage,
                cache_budget_bytes = self.cache_limit_bytes,
                "playback batch discarded because it does not fit the cache budget"
            );
            return Ok(false);
        }
    }

    fn projected_cache_usage(
        &self,
        frame_count: usize,
        prepared: Option<&PreparedDecodedBatch>,
    ) -> Result<u64, SessionRuntimeError> {
        let current_usage = self.cache_used_bytes();
        let chart_info = self.store.read().session_info();
        let chart_bytes = chart_info.raw_bytes.saturating_add(chart_info.lod_bytes);
        let clear_chart = prepared.is_some_and(|batch| batch.clear_store);
        let current_without_chart = if clear_chart {
            current_usage.saturating_sub(chart_bytes)
        } else {
            current_usage
        };
        let chart_growth = if let Some(batch) = prepared {
            self.store
                .read()
                .projected_append_bytes_f32(&batch.samples, batch.clear_store)?
        } else {
            0
        };
        let frame_growth = (frame_count as u64).saturating_mul(FRAME_LOG_BYTES_PER_ROW_ESTIMATE);
        Ok(current_without_chart
            .saturating_add(frame_growth)
            .saturating_add(chart_growth))
    }

    fn prepare_decoded(
        &self,
        decoded: &[canscope_app_core::DecodedSample],
    ) -> Option<PreparedDecodedBatch> {
        if decoded.is_empty() {
            return None;
        }
        let rollback_start = decoded
            .windows(2)
            .rposition(|pair| pair[1].timestamp < pair[0].timestamp)
            .map_or(0, |index| index + 1);
        let mut clear_store = rollback_start > 0;
        let mut clear_resume_floor = false;
        let mut samples = &decoded[rollback_start..];
        if !clear_store && let Some(resume_floor) = self.chartdata_resume_floor {
            let first_at_or_after_floor =
                samples.partition_point(|sample| sample.timestamp < resume_floor);
            if first_at_or_after_floor == samples.len() {
                return None;
            }
            samples = &samples[first_at_or_after_floor..];
            clear_resume_floor = true;
        } else if !clear_store
            && self
                .last_appended_timestamp
                .is_some_and(|last| samples[0].timestamp < last)
        {
            clear_store = true;
        }
        let mut grouped: BTreeMap<SeriesKey, Vec<(f64, f32)>> = BTreeMap::new();
        for sample in samples {
            grouped
                .entry(sample.key.clone())
                .or_default()
                .push((sample.timestamp, sample.value as f32));
        }
        Some(PreparedDecodedBatch {
            samples: grouped.into_iter().collect(),
            clear_store,
            clear_resume_floor,
            last_timestamp: samples.last()?.timestamp,
        })
    }

    fn append_prepared_decoded(
        &mut self,
        prepared: Option<PreparedDecodedBatch>,
    ) -> Result<(), SessionRuntimeError> {
        let Some(prepared) = prepared else {
            return Ok(());
        };
        if prepared.clear_store {
            self.store.read().clear();
            self.register_selected_signals()?;
            self.last_appended_timestamp = None;
            self.chartdata_resume_floor = None;
        } else if prepared.clear_resume_floor {
            self.chartdata_resume_floor = None;
        }
        self.store.read().append_batch(&prepared.samples)?;
        self.last_appended_timestamp = Some(prepared.last_timestamp);
        Ok(())
    }

    fn register_selected_signals(&self) -> Result<(), SessionRuntimeError> {
        for signal in &self.signals {
            self.store.read().register(
                signal.key.clone(),
                SeriesMeta {
                    unit: signal.unit.clone().into_boxed_str(),
                    physical_min: None,
                    physical_max: None,
                    precision: Precision::F32,
                },
            )?;
        }
        Ok(())
    }
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn resolve_project_path(project_parent: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    let path = if path.is_absolute() {
        path
    } else {
        project_parent.join(path)
    };
    canonical_or_original(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::layout::compute_lanes;
    use crate::data::client::ChartDataClient;
    use canscope_app_core::PlaybackStatus;
    use canscope_app_core::{
        ChartSignalJson, ChartViewState, DbcBinding, FileChannelMapping, FilterConfigJson,
        LaneMode, LoadState, PlaylistEntryJson, ProjectConfig, SourceChannelMapping,
    };
    use std::fs;
    use std::time::Duration;

    fn frame_log_row(timestamp: f64) -> FrameRow {
        FrameRow {
            frame: canscope_core::TraceRecord::Can(CanFrame {
                timestamp,
                bus_id: 0,
                can_id: 0x100,
                is_extended: false,
                is_remote: false,
                is_fd: false,
                is_brs: false,
                is_error: false,
                is_tx: false,
                dlc: 0,
                data: [0; 64],
            }),
            message_name: None,
            time_origin: 0.0,
            start_time: None,
            previous_timestamp: None,
        }
    }

    fn playback_frame(timestamp: f64) -> PlaybackFrame {
        PlaybackFrame::from(CanFrame {
            timestamp,
            bus_id: 0,
            can_id: 0x100,
            is_extended: false,
            is_remote: false,
            is_fd: false,
            is_brs: false,
            is_error: false,
            is_tx: false,
            dlc: 0,
            data: [0; 64],
        })
    }

    fn register_test_signal(runtime: &SessionRuntime) -> SeriesKey {
        let key = SeriesKey {
            bus_id: 0,
            can_id: 0x100,
            is_extended: false,
            signal_name: "Speed".into(),
        };
        runtime
            .store
            .read()
            .register(key.clone(), SeriesMeta::default())
            .unwrap();
        runtime.store.read().append(&key, &[(0.0, 1.0)]).unwrap();
        key
    }

    #[test]
    fn frame_log_monitor_counts_follow_eviction_and_clear() {
        let mut log = FrameLog::default();
        log.set_limit(2);
        log.append_test_row(frame_log_row(0.0));
        let mut transmitted = frame_log_row(1.0);
        if let canscope_core::TraceRecord::Can(frame) = &mut transmitted.frame {
            frame.is_tx = true;
        }
        log.append_test_row(transmitted);
        let mut error = frame_log_row(2.0);
        if let canscope_core::TraceRecord::Can(frame) = &mut error.frame {
            frame.is_error = true;
        }
        log.append_test_row(error);

        assert_eq!(log.monitor_counts(), (1, 1, 1));
        log.clear_test_rows();
        assert_eq!(log.monitor_counts(), (0, 0, 0));
    }

    #[test]
    fn frame_log_tracks_raw_previous_timestamp_in_append_order() {
        let mut log = FrameLog::default();
        log.append_test_row(frame_log_row(0.0));
        log.append_test_row(frame_log_row(0.1));
        log.append_test_row(frame_log_row(0.3));

        assert_eq!(log.row(0).unwrap().previous_timestamp, None);
        assert_eq!(log.row(1).unwrap().previous_timestamp, Some(0.0));
        assert_eq!(log.row(2).unwrap().previous_timestamp, Some(0.1));
    }

    #[test]
    fn stopping_playback_preserves_frame_log_rows() {
        let mut runtime = SessionRuntime::default();
        runtime.frame_log.append_test_row(frame_log_row(0.0));

        runtime.stop();

        assert_eq!(runtime.frame_log().len(), 1);
    }

    #[test]
    fn marking_project_saved_persists_path_and_clears_dirty_state() {
        let mut runtime = SessionRuntime::default();
        let path = PathBuf::from("/tmp/session.canscope");
        let project = ProjectConfig {
            name: "session".into(),
            ..ProjectConfig::default()
        };

        runtime.mark_project_saved(path.clone(), project.clone());

        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.project.path, Some(path));
        assert_eq!(snapshot.project.config, project);
        assert!(!snapshot.project.dirty);
    }

    #[test]
    fn loading_project_restores_dbc_bindings_filters_and_selected_signals() {
        let directory =
            std::env::temp_dir().join(format!("canscope_project_load_{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let dbc_path = directory.join("engine.dbc");
        let asc_path = directory.join("trace.asc");
        fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        fs::write(
            &asc_path,
            "date Wed Dec 31 10:00:00 2025\n\
             base hex timestamps absolute\n\
             Begin Triggerblock Wed Dec 31 10:00:00 2025\n\
             0.000000 1 100 Rx d 1 AA\n\
             0.020000 1 100 Rx d 1 BB\n\
             End Triggerblock\n",
        )
        .unwrap();
        let project_path = directory.join("session.canscope");
        let project = ProjectConfig {
            dbc_resources: vec!["engine.dbc".into()],
            dbc_bindings: vec![DbcBinding {
                bus_id: 0,
                path: "engine.dbc".into(),
            }],
            channel_ids: vec![0],
            chart_signals: vec![ChartSignalJson {
                bus_id: 0,
                can_id: 256,
                signal_name: "Speed".into(),
                unit: "km/h".into(),
                ..ChartSignalJson::default()
            }],
            filters: FilterConfigJson {
                can_id: "0x100".into(),
                time_start: "1.25".into(),
                ..FilterConfigJson::default()
            },
            playlist: Some(vec![PlaylistEntryJson {
                file_path: "trace.asc".into(),
                ..PlaylistEntryJson::default()
            }]),
            last_position: 0.01,
            ..ProjectConfig::default()
        };
        let mut runtime = SessionRuntime::default();
        let parsed_dbcs = vec![(
            fs::canonicalize(&dbc_path).unwrap(),
            canscope_dbc::parse_dbc(&dbc_path).unwrap(),
        )];

        runtime
            .load_project(project, &project_path, directory.join("cache"), parsed_dbcs)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while matches!(runtime.snapshot().load, LoadState::Indexing { .. }) {
            runtime.poll_index_task().unwrap();
            assert!(
                Instant::now() < deadline,
                "project source indexing timed out"
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.project.path, Some(project_path));
        assert!(!snapshot.project.dirty);
        assert_eq!(snapshot.filter.can_id, "0x100");
        assert_eq!(snapshot.filter.time_start, Some(1.25));
        assert_eq!(runtime.dbc_resources().len(), 1);
        assert_eq!(runtime.channel_bindings().len(), 1);
        assert_eq!(runtime.signals().len(), 1);
        assert_eq!(runtime.signals()[0].key.signal_name.as_ref(), "Speed");
        assert_eq!(runtime.playlist_entries().len(), 1);
        assert_eq!(snapshot.playback.current_time, Some(0.01));
        assert!(!snapshot.project.dirty);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn frame_log_clone_shares_immutable_chunks_and_survives_eviction() {
        let mut log = FrameLog::default();
        for index in 0..FRAME_LOG_CHUNK_CAPACITY {
            log.append_test_row(frame_log_row(index as f64));
        }
        let snapshot = log.clone();

        assert!(Arc::ptr_eq(&log.chunks[0], &snapshot.chunks[0]));
        log.evict_oldest();
        log.append_test_row(frame_log_row(FRAME_LOG_CHUNK_CAPACITY as f64));

        assert_eq!(log.len(), FRAME_LOG_CHUNK_CAPACITY);
        assert_eq!(log.first_sequence(), 1);
        assert_eq!(log.row(0), None);
        assert_eq!(log.row(1).unwrap().frame.timestamp(), 1.0);
        assert_eq!(snapshot.len(), FRAME_LOG_CHUNK_CAPACITY);
        assert_eq!(snapshot.first_sequence(), 0);
        assert_eq!(snapshot.row(0).unwrap().frame.timestamp(), 0.0);
        assert_eq!(snapshot.row(FRAME_LOG_CHUNK_CAPACITY as u64), None);
    }

    #[test]
    fn custom_cache_settings_configure_budgets_and_full_policy() {
        let mut runtime = SessionRuntime::default();
        runtime.configure_cache(&CacheSettings {
            memory_limit_mb: Some(16),
            full_policy: "stop-measurement".into(),
        });

        assert_eq!(
            runtime.store.read().session_info().budget_bytes,
            RUNTIME_MANAGED_CHART_BUDGET
        );
        assert_eq!(runtime.cache_limit_bytes(), 16 * 1024 * 1024);
        assert_eq!(runtime.memory_limit_mb, Some(16));
        assert!(matches!(
            runtime.cache_full_policy,
            CacheFullPolicy::StopMeasurement
        ));
    }

    #[test]
    fn cache_usage_combines_frame_log_with_curve_bytes_for_full_policy() {
        let mut runtime = SessionRuntime::default();
        let key = register_test_signal(&runtime);
        runtime.cache_limit_bytes = 1;
        runtime.cache_full_policy = CacheFullPolicy::ClearAll;
        runtime.frame_log.append_test_row(frame_log_row(0.0));

        assert!(runtime.cache_used_bytes() > FRAME_LOG_BYTES_PER_ROW_ESTIMATE);
        runtime.apply_memory_pressure_policy().unwrap();
        assert_eq!(runtime.frame_log.len(), 0);
        assert_eq!(runtime.store.read().sample_count(&[key]), 0);
    }

    #[test]
    fn stop_measurement_preserves_trace_and_curve_data_at_global_budget() {
        let mut runtime = SessionRuntime::default();
        let key = register_test_signal(&runtime);
        runtime.frame_log.append_test_row(frame_log_row(0.0));
        runtime.cache_limit_bytes = 1;
        runtime.cache_full_policy = CacheFullPolicy::StopMeasurement;
        let now = Instant::now();
        runtime.last_memory_pressure_sample = Some(now);

        runtime.poll_memory_pressure(now).unwrap();

        assert_eq!(runtime.frame_log().len(), 1);
        assert_eq!(runtime.store.read().sample_count(&[key]), 1);
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Stopped);
    }

    #[test]
    fn evict_oldest_keeps_cache_that_exactly_fills_budget() {
        let mut runtime = SessionRuntime::default();
        let key = register_test_signal(&runtime);
        runtime.frame_log.append_test_row(frame_log_row(0.0));
        runtime.cache_limit_bytes = runtime.cache_used_bytes();
        runtime.cache_full_policy = CacheFullPolicy::EvictOldest;
        let now = Instant::now();
        runtime.last_memory_pressure_sample = Some(now);

        runtime.poll_memory_pressure(now).unwrap();

        assert_eq!(runtime.frame_log().len(), 1);
        assert_eq!(runtime.store.read().sample_count(&[key]), 1);
    }

    #[test]
    fn stop_measurement_discards_decoded_batch_before_cache_write() {
        let mut runtime = SessionRuntime::default();
        let key = register_test_signal(&runtime);
        runtime.cache_limit_bytes = 0;
        runtime.cache_full_policy = CacheFullPolicy::StopMeasurement;
        runtime.frame_log.append_test_row(frame_log_row(0.0));
        let tick = PlaybackTick {
            frames: vec![playback_frame(1.0)],
            decoded: vec![canscope_app_core::DecodedSample {
                key: key.clone(),
                timestamp: 1.0,
                value: 2.0,
                unit: String::new(),
            }],
            ..PlaybackTick::default()
        };

        runtime.append_tick(&tick, Duration::ZERO, 0).unwrap();

        assert_eq!(runtime.store.read().sample_count(&[key]), 1);
        assert_eq!(runtime.frame_log().len(), 1);
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Stopped);
    }

    #[test]
    fn evict_oldest_policy_applies_to_trace_and_curve_data_at_global_budget() {
        let mut runtime = SessionRuntime::default();
        let key = register_test_signal(&runtime);
        for index in 0..5 {
            runtime
                .frame_log
                .append_test_row(frame_log_row(index as f64));
        }
        runtime.cache_limit_bytes = 1;
        runtime.cache_full_policy = CacheFullPolicy::EvictOldest;
        let now = Instant::now();
        runtime.last_memory_pressure_sample = Some(now);

        runtime.poll_memory_pressure(now).unwrap();

        assert!(runtime.frame_log().len() < 5);
        assert_eq!(runtime.store.read().sample_count(&[key]), 0);
    }

    #[test]
    fn frame_log_keeps_rows_beyond_legacy_fixed_limit() {
        const LEGACY_FRAME_LOG_LIMIT: usize = 200_000;

        let mut log = FrameLog::default();
        for index in 0..=LEGACY_FRAME_LOG_LIMIT {
            log.append_test_row(frame_log_row(index as f64));
        }

        assert_eq!(log.len(), LEGACY_FRAME_LOG_LIMIT + 1);
        assert_eq!(log.first_sequence(), 0);
    }

    #[test]
    fn automatic_memory_pressure_uses_system_low_watermark_hysteresis() {
        let mut runtime = SessionRuntime::default();

        assert!(!runtime.update_memory_pressure_state(
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_RECOVERY
        ));
        assert!(runtime.update_memory_pressure_state(
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK - 1,
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_RECOVERY
        ));
        assert!(runtime.update_memory_pressure_state(
            SYSTEM_MEMORY_PRESSURE_RECOVERY,
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_RECOVERY
        ));
        assert!(!runtime.update_memory_pressure_state(
            SYSTEM_MEMORY_PRESSURE_RECOVERY + 1,
            SYSTEM_MEMORY_PRESSURE_LOW_WATERMARK,
            SYSTEM_MEMORY_PRESSURE_RECOVERY
        ));
    }

    #[test]
    fn memory_pressure_sampling_is_throttled() {
        let mut runtime = SessionRuntime::default();
        let sampled_at = Instant::now();
        runtime.last_memory_pressure_sample = Some(sampled_at);

        assert!(
            runtime
                .memory_pressure(sampled_at + Duration::from_millis(999))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn frame_log_evicts_oldest_rows_in_batches() {
        let mut log = FrameLog::default();
        for index in 0..10 {
            log.append_test_row(frame_log_row(index as f64));
        }

        log.evict_oldest_count(3);

        assert_eq!(log.len(), 7);
        assert_eq!(log.first_sequence(), 3);
    }

    #[test]
    fn duplicate_paths_are_not_queued_while_indexing() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_dedupe",
            std::process::id()
        ));
        let cache_dir = test_dir.join("cache");
        fs::create_dir_all(&test_dir).unwrap();
        let first_path = test_dir.join("first.asc");
        let second_path = test_dir.join("second.asc");
        let asc = b"date Wed Dec 31 10:00:00 2025\n\
                    base hex timestamps absolute\n\
                    Begin Triggerblock Wed Dec 31 10:00:00 2025\n\
                    10.000000 1 100 Rx d 1 AA\n\
                    End Triggerblock\n";
        fs::write(&first_path, asc).unwrap();
        fs::write(&second_path, asc).unwrap();
        let first_alias = test_dir.join(".").join("first.asc");
        let second_alias = test_dir.join(".").join("second.asc");

        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&first_path, &cache_dir);
        runtime.begin_add_asc(&first_alias, &cache_dir);
        runtime.begin_add_asc(&second_path, &cache_dir);
        runtime.begin_add_asc(&second_alias, &cache_dir);
        assert_eq!(runtime.queued_indices.len(), 1);
        assert!(matches!(
            runtime.snapshot().load,
            LoadState::Indexing {
                current_index: 1,
                total_files: 2,
                ..
            }
        ));

        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.driver.playlist_entries().len() < 2 {
            runtime.poll_index_task().unwrap();
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runtime.pending_index.is_none());
        assert!(runtime.queued_indices.is_empty());
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn reordering_playlist_updates_runtime_order_and_source_revision() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_reorder",
            std::process::id()
        ));
        let cache_dir = test_dir.join("cache");
        fs::create_dir_all(&test_dir).unwrap();
        let first_path = test_dir.join("first.asc");
        let second_path = test_dir.join("second.asc");
        let asc = b"date Wed Dec 31 10:00:00 2025\n\
                    base hex timestamps absolute\n\
                    Begin Triggerblock Wed Dec 31 10:00:00 2025\n\
                    10.000000 1 100 Rx d 1 AA\n\
                    End Triggerblock\n";
        fs::write(&first_path, asc).unwrap();
        fs::write(&second_path, asc).unwrap();

        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&first_path, &cache_dir);
        runtime.begin_add_asc(&second_path, &cache_dir);
        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.playlist_entries().len() < 2 {
            runtime.poll_index_task().unwrap();
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(Duration::from_millis(5));
        }

        let initial_order = runtime
            .playlist_entries()
            .into_iter()
            .map(|entry| entry.file_path)
            .collect::<Vec<_>>();
        let decode_revision = runtime.decode_revision();
        runtime.reorder_playlist_entry(0, 1).unwrap();

        let reordered = runtime.playlist_entries();
        assert_eq!(reordered[1].file_path, initial_order[0]);
        assert_ne!(runtime.decode_revision(), decode_revision);
        assert!(runtime.snapshot().project.dirty);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn asc_playback_decodes_selected_dbc_signal_into_chartdata() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_asc_decode",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let dbc_path = test_dir.join("engine.dbc");
        let cache_dir = test_dir.join("cache");
        fs::write(
            &asc_path,
            "date Wed Dec 31 13:15:30 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 13:15:30 2025\n   0.000000 2  100             Rx   d 1 2A\nEnd Triggerblock\n",
        )
        .unwrap();
        fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        let key = SeriesKey {
            bus_id: 0,
            can_id: 0x100,
            is_extended: false,
            signal_name: "Speed".into(),
        };
        let signal = ChartSignalRef {
            key: key.clone(),
            name: "Speed".into(),
            unit: "km/h".into(),
            color: [255, 0, 0, 255],
        };
        let mut runtime = SessionRuntime::default();
        runtime
            .set_project(ProjectConfig {
                channel_mappings: vec![FileChannelMapping {
                    file_path: asc_path.to_string_lossy().into_owned(),
                    mappings: vec![SourceChannelMapping {
                        source_bus_id: 1,
                        logical_bus_id: 0,
                    }],
                }],
                ..ProjectConfig::default()
            })
            .unwrap();
        runtime.begin_add_asc(&asc_path, &cache_dir);
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if runtime.poll_index_task().unwrap() {
                break;
            }
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        runtime.import_dbc(&dbc_path).unwrap();
        runtime.bind_dbc(0, true, vec![dbc_path.clone()]).unwrap();
        runtime.set_signals(vec![signal]).unwrap();
        runtime.set_speed(PlaybackSpeed::Max);
        assert_eq!(runtime.snapshot().source_meta.time_origin, 47_730.0);
        assert_eq!(
            runtime.snapshot().source_meta.start_time.as_deref(),
            Some("2025-12-31T13:15:30")
        );
        runtime.play().unwrap();

        let tick = runtime.tick(Instant::now()).unwrap();

        assert_eq!(tick.frames.len(), 1);
        assert_eq!(tick.frames[0].can_frame().unwrap().bus_id, 0);
        assert_eq!(tick.decoded.len(), 1);
        assert_eq!(tick.decoded[0].value, 42.0);
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
        assert_eq!(
            runtime
                .store
                .read()
                .value_at(&key, 0.0, canscope_chartdata::Direction::Nearest)
                .unwrap()
                .value,
            42.0
        );
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Stopped);
        assert_eq!(runtime.frame_log().len(), 1);
        runtime.stop();
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
        assert_eq!(runtime.frame_log().len(), 1);
        runtime.play().unwrap();
        assert_eq!(runtime.store.read().session_info().total_samples, 0);
        assert_eq!(runtime.frame_log().len(), 0);
        runtime.stop();
        runtime.seek_to(0.0).unwrap();
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Stopped);
        assert_eq!(runtime.store.read().session_info().total_samples, 0);
        runtime.play().unwrap();
        let replayed = runtime.tick(Instant::now()).unwrap();
        assert_eq!(replayed.decoded.len(), 1);
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
        drop(runtime);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn playback_frame_log_keeps_rows_after_timestamp_origin_normalization() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_frame_log_origin",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let cache_dir = test_dir.join("cache");
        fs::write(
            &asc_path,
            "date Wed Dec 31 00:00:00 2025\n\
             base hex timestamps absolute\n\
             Begin Triggerblock Wed Dec 31 00:00:00 2025\n\
             10.000000 1 100 Rx d 1 AA\n\
             10.100000 1 100 Rx d 1 BB\n\
             End Triggerblock\n",
        )
        .unwrap();

        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&asc_path, &cache_dir);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !runtime.poll_index_task().unwrap() {
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        runtime.play().unwrap();

        let start = Instant::now();
        let first = runtime.tick(start).unwrap();
        let second = runtime.tick(start + Duration::from_millis(100)).unwrap();

        assert_eq!(first.frames[0].timestamp, 0.0);
        assert!((second.frames[0].timestamp - 0.1).abs() < 1e-9);
        assert_eq!(runtime.frame_log().len(), 2);
        assert!(
            (runtime
                .frame_log()
                .row(runtime.frame_log().first_sequence() + 1)
                .unwrap()
                .frame
                .timestamp()
                - 0.1)
                .abs()
                < 1e-9
        );

        drop(runtime);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn mixed_playback_frame_log_keeps_rows_after_timestamp_regression() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_mixed_frame_log",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let cache_dir = test_dir.join("cache");
        fs::write(
            &asc_path,
            "date Wed Dec 31 00:00:00 2025\n\
             base hex timestamps absolute\n\
             Begin Triggerblock Wed Dec 31 00:00:00 2025\n\
             10.000000 1 100 Rx d 1 AA\n\
             10.100000 CANFD 1 101 Rx 0 0 d 1 1 BB\n\
             10.050000 L17 1A Rx 1 CC checksum = 00\n\
             10.200000 1 102 Rx d 1 DD\n\
             End Triggerblock\n",
        )
        .unwrap();

        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&asc_path, &cache_dir);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !runtime.poll_index_task().unwrap() {
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        runtime.play().unwrap();

        let start = Instant::now();
        runtime.tick(start).unwrap();
        runtime.tick(start + Duration::from_millis(200)).unwrap();
        runtime.tick(start + Duration::from_millis(400)).unwrap();

        assert_eq!(runtime.frame_log().len(), 4);
        let first = runtime.frame_log().first_sequence();
        let rows = (first..first + 4)
            .map(|sequence| runtime.frame_log().row(sequence).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            rows.iter()
                .map(|row| row.frame.type_label())
                .collect::<Vec<_>>(),
            ["CAN", "CAN FD", "LIN", "CAN"]
        );
        assert!((rows[2].frame.timestamp() - 0.05).abs() < 1e-9);

        drop(runtime);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn stepping_back_preserves_chartdata_history() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_step_back",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let dbc_path = test_dir.join("engine.dbc");
        let cache_dir = test_dir.join("cache");
        fs::write(
            &asc_path,
            "date Wed Dec 31 00:00:00 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 00:00:00 2025\n   0.000000 1  100             Rx   d 1 2A\n   0.010000 1  100             Rx   d 1 2B\n   0.020000 1  100             Rx   d 1 2C\n   0.030000 1  100             Rx   d 1 2D\n   0.040000 1  100             Rx   d 1 2E\nEnd Triggerblock\n",
        )
        .unwrap();
        fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        let key = SeriesKey {
            bus_id: 0,
            can_id: 0x100,
            is_extended: false,
            signal_name: "Speed".into(),
        };
        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&asc_path, &cache_dir);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !runtime.poll_index_task().unwrap() {
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        runtime.import_dbc(&dbc_path).unwrap();
        runtime.bind_dbc(0, true, vec![dbc_path.clone()]).unwrap();
        runtime
            .set_signals(vec![ChartSignalRef {
                key: key.clone(),
                name: "Speed".into(),
                unit: "km/h".into(),
                color: [255, 0, 0, 255],
            }])
            .unwrap();
        runtime.play().unwrap();

        let start = Instant::now();
        let first = runtime.tick(start).unwrap();
        let second = runtime.tick(start + Duration::from_millis(100)).unwrap();
        let third = runtime.tick(start + Duration::from_millis(300)).unwrap();
        assert_eq!(first.decoded[0].timestamp, 0.0);
        assert_eq!(second.decoded[0].timestamp, 0.01);
        assert_eq!(
            third
                .decoded
                .iter()
                .map(|sample| sample.timestamp)
                .collect::<Vec<_>>(),
            [0.02, 0.03]
        );
        assert_eq!(runtime.store.read().session_info().total_samples, 4);
        assert_eq!(runtime.frame_log().len(), 4);
        runtime.pause();

        let current_step = runtime.step_back().unwrap().unwrap();
        let stepped_back = runtime.step_back().unwrap().unwrap();

        assert_eq!(current_step.decoded[0].timestamp, 0.03);
        assert!((stepped_back.decoded[0].timestamp - 0.02).abs() < 1e-9);
        assert_eq!(
            runtime.latest_timestamp(),
            Some(stepped_back.decoded[0].timestamp)
        );
        assert_eq!(runtime.store.read().session_info().total_samples, 4);
        assert_eq!(
            runtime
                .store
                .read()
                .value_at(&key, 0.02, canscope_chartdata::Direction::Nearest)
                .unwrap()
                .value,
            44.0
        );
        assert_eq!(runtime.frame_log().len(), 6);

        runtime.play().unwrap();
        runtime.tick(Instant::now()).unwrap();
        assert!(runtime.store.read().session_info().total_samples >= 3);
        assert_eq!(
            runtime
                .store
                .read()
                .value_at(&key, 0.02, canscope_chartdata::Direction::Nearest)
                .unwrap()
                .value,
            44.0
        );
        runtime.pause();
        let samples_before_step_forward = runtime.store.read().session_info().total_samples;
        runtime.step_forward().unwrap();
        assert_eq!(
            runtime.store.read().session_info().total_samples,
            samples_before_step_forward
        );
        drop(runtime);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn loop_wrap_clears_chartdata_but_preserves_frame_log_rows() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_loop",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let dbc_path = test_dir.join("engine.dbc");
        let cache_dir = test_dir.join("cache");
        fs::write(
            &asc_path,
            "date Wed Dec 31 00:00:00 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 00:00:00 2025\n   0.000000 1  100             Rx   d 1 2A\n   0.010000 1  100             Rx   d 1 2B\n   0.020000 1  100             Rx   d 1 2C\nEnd Triggerblock\n",
        )
        .unwrap();
        fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        let key = SeriesKey {
            bus_id: 0,
            can_id: 0x100,
            is_extended: false,
            signal_name: "Speed".into(),
        };
        let mut runtime = SessionRuntime::default();
        runtime.begin_add_asc(&asc_path, &cache_dir);
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if runtime.poll_index_task().unwrap() {
                break;
            }
            assert!(Instant::now() < deadline, "ASC indexing timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        runtime.import_dbc(&dbc_path).unwrap();
        runtime.bind_dbc(0, true, vec![dbc_path.clone()]).unwrap();
        runtime
            .set_signals(vec![ChartSignalRef {
                key: key.clone(),
                name: "Speed".into(),
                unit: "km/h".into(),
                color: [255, 0, 0, 255],
            }])
            .unwrap();
        runtime.driver.set_loop(true);
        runtime.play().unwrap();

        let start = Instant::now();
        let initial = runtime.tick(start).unwrap();
        let middle = runtime
            .tick(start + std::time::Duration::from_millis(100))
            .unwrap();
        let third = runtime
            .tick(start + std::time::Duration::from_millis(200))
            .unwrap();
        let wrapped = runtime
            .tick(start + std::time::Duration::from_millis(300))
            .unwrap();

        assert_eq!(initial.decoded.len(), 1);
        assert_eq!(initial.decoded[0].timestamp, 0.0);
        assert_eq!(middle.decoded[0].timestamp, 0.01);
        assert_eq!(third.decoded[0].timestamp, 0.02);
        assert_eq!(wrapped.decoded[0].timestamp, 0.0);
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
        let expected_frames = initial
            .frames
            .iter()
            .chain(&middle.frames)
            .chain(&third.frames)
            .chain(&wrapped.frames)
            .collect::<Vec<_>>();
        assert_eq!(runtime.frame_log().len(), expected_frames.len());
        for (index, frame) in expected_frames.into_iter().enumerate() {
            let logged = runtime
                .frame_log()
                .row(runtime.frame_log().first_sequence() + index as u64)
                .unwrap();
            assert!((logged.frame.timestamp() - frame.timestamp).abs() < 1e-9);
        }
        assert_eq!(
            runtime
                .store
                .read()
                .value_at(&key, 0.0, canscope_chartdata::Direction::Nearest)
                .unwrap()
                .timestamp,
            0.0
        );
        drop(runtime);
        fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    #[ignore = "manual N4b tick and sparse/full signal benchmark"]
    fn benchmark_tick_and_chart_p95() {
        let test_dir = std::env::temp_dir().join(format!(
            "canscope_session_runtime_{}_tick_bench",
            std::process::id()
        ));
        fs::create_dir_all(&test_dir).unwrap();
        let asc_path = test_dir.join("trace.asc");
        let dbc_path = test_dir.join("engine.dbc");
        let cache_dir = test_dir.join("cache");
        let mut asc = String::from(
            "date Wed Dec 31 13:15:30 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 13:15:30 2025\n",
        );
        for index in 0..100_000 {
            asc.push_str(&format!(
                "   {:.6} 1  100             Rx   d 8 00 00 00 00 00 00 00 00\n",
                index as f64 / 1000.0
            ));
        }
        asc.push_str("End Triggerblock\n");
        fs::write(&asc_path, asc).unwrap();

        let mut dbc = String::from("BO_ 256 Engine: 8 ECU\n");
        for index in 0..50 {
            dbc.push_str(&format!(
                " SG_ Signal{index:02} : 0|1@1+ (1,0) [0|1] \"\" ECU\n"
            ));
        }
        fs::write(&dbc_path, dbc).unwrap();

        let mut results = Vec::new();
        for selected_count in [1, 50] {
            let mut runtime = SessionRuntime::default();
            runtime.begin_add_asc(&asc_path, &cache_dir);
            let deadline = Instant::now() + Duration::from_secs(10);
            while !runtime.poll_index_task().unwrap() {
                assert!(Instant::now() < deadline, "ASC indexing timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
            runtime.import_dbc(&dbc_path).unwrap();
            runtime.bind_dbc(0, true, vec![dbc_path.clone()]).unwrap();
            let signals = runtime.dbc_signals(0);
            assert_eq!(signals.len(), 50);
            let selected_signals = signals[..selected_count].to_vec();
            runtime.select_signals(selected_signals.clone()).unwrap();
            runtime.play().unwrap();

            let visible: Vec<_> = selected_signals
                .iter()
                .map(|signal| signal.key.clone())
                .collect();
            let layout = compute_lanes((0.0, 0.0, 800.0, 400.0), &visible, LaneMode::Overlay, 0.0);
            let mut chart_client =
                ChartDataClient::new(Arc::clone(&runtime.store), selected_signals, None);
            let view = ChartViewState::default();
            let start = Instant::now();
            let mut tick_samples_ms = Vec::with_capacity(100);
            let mut chart_samples_ms = Vec::with_capacity(100);
            for frame in 0..100 {
                let target = start + Duration::from_millis(frame * 10);
                let before = Instant::now();
                runtime.tick(target).unwrap();
                tick_samples_ms.push(before.elapsed().as_secs_f64() * 1000.0);
                let latest = runtime.latest_timestamp().unwrap_or(0.0);
                let before_scene = Instant::now();
                chart_client
                    .update(&view, (800.0, 400.0), &visible, latest, &layout)
                    .unwrap();
                chart_samples_ms.push(before_scene.elapsed().as_secs_f64() * 1000.0);
            }
            tick_samples_ms.sort_by(f64::total_cmp);
            chart_samples_ms.sort_by(f64::total_cmp);
            let tick_p95 = tick_samples_ms[(tick_samples_ms.len() * 95).div_ceil(100) - 1];
            let chart_p95 = chart_samples_ms[(chart_samples_ms.len() * 95).div_ceil(100) - 1];
            results.push((selected_count, tick_p95, chart_p95));
        }

        println!(
            "N4b real ASC+DBC p95 (100 Hz, 100k frames, 50 DBC signals): tick one/fifty={:.3}/{:.3}ms, chart-scene one/fifty={:.3}/{:.3}ms",
            results[0].1, results[1].1, results[0].2, results[1].2
        );
        drop(results);
        fs::remove_dir_all(test_dir).unwrap();
    }
}
