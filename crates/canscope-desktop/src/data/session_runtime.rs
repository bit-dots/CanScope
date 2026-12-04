use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;

use canscope_app_core::{
    ChannelBinding, ChartSignalRef, DbcConflictPolicy, DbcResource, FrameRow, IndexTaskMessage,
    LoopScope, PlaybackDriver, PlaybackDriverError, PlaybackFrame, PlaybackMode, PlaybackTick,
    PlaylistEntrySnapshot, ProjectConfig, SessionSnapshot, SourceChannelMapping,
    SourceQuerySnapshot, start_asc_index_task,
};
#[cfg(test)]
use canscope_app_core::{FrameFilter, FramePage};
use canscope_chartdata::{
    AppendError, ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta,
};
use canscope_core::CanFrame;
use parking_lot::RwLock;
use thiserror::Error;

const FRAME_LOG_LIMIT: usize = 200_000;
const FRAME_LOG_CHUNK_CAPACITY: usize = 400;

pub struct SessionRuntime {
    pub store: Arc<RwLock<ChartDataStore>>,
    driver: PlaybackDriver,
    signals: Vec<ChartSignalRef>,
    pending_index: Option<PendingIndex>,
    queued_indices: VecDeque<(std::path::PathBuf, std::path::PathBuf)>,
    last_appended_timestamp: Option<f64>,
    chartdata_resume_floor: Option<f64>,
    frame_log: FrameLog,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
}

#[derive(Clone, Default)]
pub struct FrameLog {
    chunks: VecDeque<Arc<FrameLogChunk>>,
    first_offset: usize,
    len: usize,
    next_sequence: u64,
}

struct FrameLogChunk {
    rows: Vec<(u64, FrameRow)>,
}

impl FrameLog {
    pub fn len(&self) -> usize {
        self.len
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

    fn last_timestamp(&self) -> Option<f64> {
        self.chunks
            .back()
            .and_then(|chunk| chunk.rows.last())
            .map(|(_, row)| row.frame.timestamp)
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

    fn append(&mut self, frame: &PlaybackFrame, driver: &PlaybackDriver) {
        let can_frame = CanFrame {
            timestamp: frame.timestamp,
            bus_id: frame.bus_id,
            can_id: frame.can_id,
            is_extended: frame.is_extended,
            is_remote: frame.is_remote,
            is_fd: frame.is_fd,
            is_brs: frame.is_brs,
            is_error: frame.is_error,
            is_tx: frame.is_tx,
            dlc: frame.dlc,
            data: *frame.data,
        };
        let (time_origin, start_time) = driver.frame_time_context(frame);
        self.append_row(FrameRow {
            frame: can_frame,
            message_name: frame.message_name.clone(),
            time_origin,
            start_time,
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
    }

    fn append_row(&mut self, row: FrameRow) {
        if self.len == FRAME_LOG_LIMIT {
            self.evict_oldest();
        }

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

    #[cfg(test)]
    pub fn clear_test_rows(&mut self) {
        self.clear();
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
}

impl Default for SessionRuntime {
    fn default() -> Self {
        Self {
            store: Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
                512 * 1024 * 1024,
            )))),
            driver: PlaybackDriver::default(),
            signals: Vec::new(),
            pending_index: None,
            queued_indices: VecDeque::new(),
            last_appended_timestamp: None,
            chartdata_resume_floor: None,
            frame_log: FrameLog::default(),
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
        }
    }
}

impl SessionRuntime {
    pub fn begin_add_asc(&mut self, path: impl AsRef<Path>, cache_dir: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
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
        for path in paths {
            self.begin_add_asc(path, &cache_dir);
        }
    }

    fn start_index_task(&mut self, path: std::path::PathBuf, cache_dir: std::path::PathBuf) {
        let (receiver, worker) = start_asc_index_task(path.clone(), cache_dir);
        self.driver.session.load = canscope_app_core::LoadState::Indexing { indexed_frames: 0 };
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
                    self.driver.session.load =
                        canscope_app_core::LoadState::Indexing { indexed_frames };
                }
                Ok(IndexTaskMessage::Complete(result)) => {
                    let pending = self.pending_index.take().expect("pending task exists");
                    if pending.worker.join().is_err() {
                        self.driver.session.load = canscope_app_core::LoadState::Error {
                            message: "ASC index worker panicked".into(),
                        };
                        return Err(SessionRuntimeError::IndexWorkerPanicked);
                    }
                    match *result {
                        Ok(reader) => {
                            let result = self.driver.add_reader(reader, pending.path);
                            self.start_queued_index();
                            result?;
                            return Ok(true);
                        }
                        Err(error) => {
                            self.driver.session.load = canscope_app_core::LoadState::Error {
                                message: error.to_string(),
                            };
                            self.start_queued_index();
                            return Err(PlaybackDriverError::from(error).into());
                        }
                    }
                }
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => {
                    let pending = self.pending_index.take().expect("pending task exists");
                    if pending.worker.join().is_err() {
                        self.driver.session.load = canscope_app_core::LoadState::Error {
                            message: "ASC index worker panicked".into(),
                        };
                        return Err(SessionRuntimeError::IndexWorkerPanicked);
                    }
                    self.driver.session.load = canscope_app_core::LoadState::Error {
                        message: "ASC index worker disconnected before reporting a result".into(),
                    };
                    self.start_queued_index();
                    return Err(SessionRuntimeError::IndexWorkerDisconnected);
                }
            }
        }
    }

    pub fn import_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), SessionRuntimeError> {
        self.driver.import_dbc(path)?;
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

    pub fn source_query_revision(&self) -> u64 {
        self.driver.source_query_revision()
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

    pub fn clear_frame_log(&mut self) {
        self.frame_log.clear();
    }

    pub fn decode_frame_signals(
        &self,
        frame: &CanFrame,
    ) -> Result<Vec<canscope_app_core::DecodedSignal>, SessionRuntimeError> {
        Ok(self.driver.decode_frame_signals(frame)?)
    }

    #[cfg(test)]
    fn query_frame_page_for_test(
        &self,
        filter: &FrameFilter,
        offset: u64,
        limit: usize,
    ) -> Result<FramePage, SessionRuntimeError> {
        Ok(self.driver.query_frame_page(filter, offset, limit)?)
    }

    pub fn source_query_snapshot(&self) -> SourceQuerySnapshot {
        self.driver.source_query_snapshot()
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
        self.frame_log.clear();
    }

    pub fn set_speed(&mut self, speed: f64) {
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
        self.append_step_tick(&tick);
        Ok(Some(tick))
    }

    pub fn step_back(&mut self) -> Result<Option<PlaybackTick>, SessionRuntimeError> {
        let Some(tick) = self.driver.step_back()? else {
            return Ok(None);
        };
        self.append_step_tick(&tick);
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
        let tick = self.driver.tick(now)?;
        self.append_tick(&tick)?;
        Ok(tick)
    }

    fn append_tick(&mut self, tick: &PlaybackTick) -> Result<(), SessionRuntimeError> {
        let chartdata_reset = self.append_decoded(tick)?;
        let frame_rollback_start = tick
            .frames
            .windows(2)
            .rposition(|pair| pair[1].timestamp < pair[0].timestamp)
            .map(|index| index + 1);
        let crossed_previous_tick = tick.frames.first().is_some_and(|frame| {
            self.frame_log
                .last_timestamp()
                .is_some_and(|last| frame.timestamp < last)
        });
        if chartdata_reset || frame_rollback_start.is_some() || crossed_previous_tick {
            self.frame_log.clear();
        }
        let frame_start = frame_rollback_start.unwrap_or(0);
        self.frame_log
            .append_batch(&tick.frames[frame_start..], &self.driver);
        Ok(())
    }

    fn append_step_tick(&mut self, tick: &PlaybackTick) {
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
    }

    fn append_decoded(&mut self, tick: &PlaybackTick) -> Result<bool, SessionRuntimeError> {
        if tick.decoded.is_empty() {
            return Ok(false);
        }
        let rollback_start = tick
            .decoded
            .windows(2)
            .rposition(|pair| pair[1].timestamp < pair[0].timestamp)
            .map_or(0, |index| index + 1);
        let mut reset = rollback_start > 0;
        if rollback_start > 0 {
            self.store.read().clear();
            self.register_selected_signals()?;
            self.last_appended_timestamp = None;
            self.chartdata_resume_floor = None;
        }
        let mut decoded = &tick.decoded[rollback_start..];
        if let Some(resume_floor) = self.chartdata_resume_floor {
            let first_at_or_after_floor =
                decoded.partition_point(|sample| sample.timestamp < resume_floor);
            if first_at_or_after_floor == decoded.len() {
                return Ok(false);
            }
            decoded = &decoded[first_at_or_after_floor..];
            self.chartdata_resume_floor = None;
        } else if self
            .last_appended_timestamp
            .is_some_and(|last| decoded[0].timestamp < last)
        {
            reset = true;
            self.store.read().clear();
            self.register_selected_signals()?;
            self.last_appended_timestamp = None;
        }
        let mut grouped: BTreeMap<SeriesKey, Vec<(f64, f32)>> = BTreeMap::new();
        for sample in decoded {
            grouped
                .entry(sample.key.clone())
                .or_default()
                .push((sample.timestamp, sample.value as f32));
        }
        let batch = grouped.into_iter().collect::<Vec<_>>();
        self.store.read().append_batch(&batch)?;
        self.last_appended_timestamp = decoded.last().map(|sample| sample.timestamp);
        Ok(reset)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::layout::compute_lanes;
    use crate::data::client::ChartDataClient;
    use canscope_app_core::PlaybackStatus;
    use canscope_app_core::{
        ChartViewState, FileChannelMapping, LaneMode, ProjectConfig, SourceChannelMapping,
    };
    use std::fs;
    use std::time::Duration;

    fn frame_log_row(timestamp: f64) -> FrameRow {
        FrameRow {
            frame: CanFrame {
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
            },
            message_name: None,
            time_origin: 0.0,
            start_time: None,
        }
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
        assert_eq!(log.row(1).unwrap().frame.timestamp, 1.0);
        assert_eq!(snapshot.len(), FRAME_LOG_CHUNK_CAPACITY);
        assert_eq!(snapshot.first_sequence(), 0);
        assert_eq!(snapshot.row(0).unwrap().frame.timestamp, 0.0);
        assert_eq!(snapshot.row(FRAME_LOG_CHUNK_CAPACITY as u64), None);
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
        assert_eq!(runtime.snapshot().source_meta.time_origin, 47_730.0);
        assert_eq!(
            runtime.snapshot().source_meta.start_time.as_deref(),
            Some("2025-12-31T13:15:30")
        );
        runtime.play().unwrap();

        let tick = runtime.tick(Instant::now()).unwrap();

        assert_eq!(tick.frames.len(), 1);
        assert_eq!(tick.frames[0].bus_id, 0);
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
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Playing);
        runtime.seek_to(0.0).unwrap();
        assert_eq!(runtime.snapshot().playback.state, PlaybackStatus::Paused);
        assert_eq!(runtime.store.read().session_info().total_samples, 0);
        runtime.play().unwrap();
        let replayed = runtime.tick(Instant::now()).unwrap();
        assert_eq!(replayed.decoded.len(), 1);
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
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
        let second = runtime.tick(start + Duration::from_millis(25)).unwrap();
        assert_eq!(first.decoded[0].timestamp, 0.0);
        assert_eq!(
            second
                .decoded
                .iter()
                .map(|sample| sample.timestamp)
                .collect::<Vec<_>>(),
            [0.01, 0.02]
        );
        assert_eq!(runtime.store.read().session_info().total_samples, 3);
        assert_eq!(runtime.frame_log().len(), 3);
        runtime.pause();

        let current_step = runtime.step_back().unwrap().unwrap();
        let stepped_back = runtime.step_back().unwrap().unwrap();

        assert_eq!(current_step.decoded[0].timestamp, 0.02);
        assert!(stepped_back.decoded[0].timestamp < 0.02);
        assert_eq!(
            runtime.latest_timestamp(),
            Some(stepped_back.decoded[0].timestamp)
        );
        assert_eq!(runtime.store.read().session_info().total_samples, 3);
        assert_eq!(
            runtime
                .store
                .read()
                .value_at(&key, 0.02, canscope_chartdata::Direction::Nearest)
                .unwrap()
                .value,
            44.0
        );
        assert_eq!(runtime.frame_log().len(), 5);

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
    fn loop_wrap_clears_chartdata_before_appending_restarted_timestamps() {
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
        let wrapped = runtime
            .tick(start + std::time::Duration::from_millis(100))
            .unwrap();

        assert_eq!(initial.decoded.len(), 1);
        assert_eq!(wrapped.decoded.first().unwrap().timestamp, 0.01);
        assert_eq!(wrapped.decoded.last().unwrap().timestamp, 0.0);
        assert_eq!(runtime.store.read().session_info().total_samples, 1);
        assert_eq!(runtime.frame_log().len(), 1);
        assert_eq!(
            runtime
                .frame_log()
                .row(runtime.frame_log().first_sequence())
                .unwrap()
                .frame
                .timestamp,
            0.0
        );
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
    #[ignore = "manual N4b SourceQuery and sparse/full signal benchmark"]
    fn benchmark_source_query_and_tick_p95() {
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
            let mut query_samples_ms = Vec::with_capacity(30);
            let query_filter = FrameFilter {
                can_id: "0x100".into(),
                data_hex: "00".into(),
                ..FrameFilter::default()
            };
            for sample in 0..30 {
                let offset = match sample % 3 {
                    0 => 0,
                    1 => 50_000,
                    _ => 99_000,
                };
                let before_query = Instant::now();
                let page = runtime
                    .query_frame_page_for_test(&query_filter, offset, 512)
                    .unwrap();
                query_samples_ms.push(before_query.elapsed().as_secs_f64() * 1000.0);
                assert_eq!(page.total, 100_000);
                assert_eq!(page.rows.len(), 512);
            }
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
            query_samples_ms.sort_by(f64::total_cmp);
            let tick_p95 = tick_samples_ms[(tick_samples_ms.len() * 95).div_ceil(100) - 1];
            let chart_p95 = chart_samples_ms[(chart_samples_ms.len() * 95).div_ceil(100) - 1];
            let query_p95 = query_samples_ms[(query_samples_ms.len() * 95).div_ceil(100) - 1];
            results.push((selected_count, tick_p95, chart_p95, query_p95));
        }

        println!(
            "N4b real ASC+DBC p95 (100 Hz, 100k frames, 50 DBC signals): tick one/fifty={:.3}/{:.3}ms, chart-scene one/fifty={:.3}/{:.3}ms, SourceQuery one/fifty={:.3}/{:.3}ms",
            results[0].1, results[1].1, results[0].2, results[1].2, results[0].3, results[1].3
        );
        drop(results);
        fs::remove_dir_all(test_dir).unwrap();
    }
}
