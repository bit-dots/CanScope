use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;

use canscope_app_core::{
    ChartSignalRef, IndexTaskMessage, PlaybackDriver, PlaybackDriverError, PlaybackTick,
    SessionSnapshot, start_asc_index_task,
};
use canscope_chartdata::{
    AppendError, ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta,
};
use parking_lot::RwLock;
use thiserror::Error;

pub struct SessionRuntime {
    pub store: Arc<RwLock<ChartDataStore>>,
    driver: PlaybackDriver,
    signals: Vec<ChartSignalRef>,
    pending_index: Option<PendingIndex>,
    last_appended_timestamp: Option<f64>,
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
            last_appended_timestamp: None,
        }
    }
}

impl SessionRuntime {
    pub fn begin_add_asc(&mut self, path: impl AsRef<Path>, cache_dir: impl AsRef<Path>) {
        let path = path.as_ref().to_path_buf();
        let (receiver, worker) =
            start_asc_index_task(path.clone(), cache_dir.as_ref().to_path_buf());
        self.driver.session.load = canscope_app_core::LoadState::Indexing { indexed_frames: 0 };
        self.pending_index = Some(PendingIndex {
            path,
            receiver,
            worker,
        });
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
                            self.driver.add_reader(reader, pending.path)?;
                            return Ok(true);
                        }
                        Err(error) => {
                            self.driver.session.load = canscope_app_core::LoadState::Error {
                                message: error.to_string(),
                            };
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
                    return Err(SessionRuntimeError::IndexWorkerDisconnected);
                }
            }
        }
    }

    pub fn import_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), SessionRuntimeError> {
        self.driver.import_dbc(path)?;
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

    pub fn dbc_signals(&self, bus_id: u8) -> Vec<ChartSignalRef> {
        self.driver.session.dbc.chart_signals(bus_id)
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

    pub fn latest_timestamp(&self) -> Option<f64> {
        self.driver.session.playback.current_time
    }

    pub fn play(&mut self) -> Result<(), SessionRuntimeError> {
        if self.driver.session.playback.state == canscope_app_core::PlaybackStatus::Stopped {
            self.store.read().clear();
            self.register_selected_signals()?;
            self.last_appended_timestamp = None;
        }
        self.driver.play()?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn seek_to(&mut self, timestamp: f64) -> Result<(), SessionRuntimeError> {
        self.driver.seek_to(timestamp)?;
        self.store.read().clear();
        self.register_selected_signals()?;
        self.last_appended_timestamp = None;
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) -> Result<PlaybackTick, SessionRuntimeError> {
        let tick = self.driver.tick(now)?;
        self.append_decoded(&tick)?;
        Ok(tick)
    }

    fn append_decoded(&mut self, tick: &PlaybackTick) -> Result<(), SessionRuntimeError> {
        if tick.decoded.is_empty() {
            return Ok(());
        }
        let rollback_start = tick
            .decoded
            .windows(2)
            .rposition(|pair| pair[1].timestamp < pair[0].timestamp)
            .map_or(0, |index| index + 1);
        let decoded = &tick.decoded[rollback_start..];
        if rollback_start > 0
            || self
                .last_appended_timestamp
                .is_some_and(|last| decoded[0].timestamp < last)
        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::PlaybackStatus;
    use std::fs;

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
            "date Wed Dec 31 13:15:30 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 13:15:30 2025\n   0.000000 1  100             Rx   d 1 2A\nEnd Triggerblock\n",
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
        runtime.play().unwrap();

        let tick = runtime.tick(Instant::now()).unwrap();

        assert_eq!(tick.frames.len(), 1);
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
}
