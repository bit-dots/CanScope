use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use canscope_chartdata::SeriesKey;
use canscope_parser::{AscReader, ParseError};
use canscope_playback::{
    LoopScope, PlaybackEngine, PlaybackError, PlaybackFrame, PlaybackMode, PlaybackState,
    PlaylistEngine, PlaylistEntry,
};
use thiserror::Error;

use crate::{
    DbcConflictPolicy, DbcRegistryError, LoadState, PlaybackSnapshot, PlaybackStatus,
    ProjectConfig, SessionState, SourceChannelMapping, source::AscSource,
};

const MAX_BATCH: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedSample {
    pub key: SeriesKey,
    pub timestamp: f64,
    pub value: f64,
    pub unit: String,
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
}

pub struct PlaybackDriver {
    pub session: SessionState,
    playback_mode: PlaybackMode,
    loop_scope: LoopScope,
}

impl Default for PlaybackDriver {
    fn default() -> Self {
        Self {
            session: SessionState::default(),
            playback_mode: PlaybackMode::Continuous,
            loop_scope: LoopScope::All,
        }
    }
}

impl PlaybackDriver {
    pub fn add_asc(
        &mut self,
        path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
    ) -> Result<(), PlaybackDriverError> {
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
        path: impl Into<std::path::PathBuf>,
    ) -> Result<(), PlaybackDriverError> {
        let source = AscSource::from_reader(reader, path);
        let metadata = source.metadata().clone();
        let file_path = source.path().to_string_lossy().into_owned();
        let file_name = source
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| file_path.clone());
        let channel_mapping = project_channel_mapping(&self.session.project.config, &file_path);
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
        self.session.revision = self.session.revision.saturating_add(1);
        self.refresh_snapshot();
        Ok(())
    }

    pub fn import_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), PlaybackDriverError> {
        self.session.dbc.import(path)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.session.revision = self.session.revision.saturating_add(1);
        Ok(())
    }

    pub fn remove_dbc(&mut self, path: impl AsRef<Path>) -> Result<(), PlaybackDriverError> {
        self.session.dbc.remove(path);
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.session.revision = self.session.revision.saturating_add(1);
        Ok(())
    }

    pub fn set_channel_dbcs(
        &mut self,
        bus_id: u8,
        enabled: bool,
        paths: Vec<std::path::PathBuf>,
    ) -> Result<(), PlaybackDriverError> {
        self.session
            .dbc
            .set_channel_bindings(bus_id, enabled, paths)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.session.revision = self.session.revision.saturating_add(1);
        Ok(())
    }

    pub fn set_conflict_policy(
        &mut self,
        policy: DbcConflictPolicy,
    ) -> Result<(), PlaybackDriverError> {
        self.session.dbc.set_conflict_policy(policy)?;
        if let Some(engine) = &mut self.session.engine {
            engine.set_dbcs(self.session.dbc.merged_dbcs())?;
        }
        self.session.revision = self.session.revision.saturating_add(1);
        Ok(())
    }

    pub fn set_chart_signals(&mut self, signals: impl IntoIterator<Item = SeriesKey>) {
        let next: std::collections::BTreeSet<_> = signals.into_iter().collect();
        if self.session.chart_signals != next {
            self.session.chart_signals = next;
            self.session.revision = self.session.revision.saturating_add(1);
        }
    }

    pub fn set_project(&mut self, project: ProjectConfig) -> Result<(), PlaybackDriverError> {
        self.session.project.config = project;
        if let Some(engine) = &mut self.session.engine {
            let mappings: Vec<_> = engine
                .entries()
                .iter()
                .map(|entry| {
                    (
                        entry.file_path.clone(),
                        project_channel_mapping(&self.session.project.config, &entry.file_path),
                    )
                })
                .collect();
            for (file_path, mapping) in mappings {
                engine.set_file_channel_mapping(&file_path, mapping)?;
            }
        }
        self.session.project.dirty = true;
        self.session.revision = self.session.revision.saturating_add(1);
        Ok(())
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
    frame
        .signals
        .iter()
        .flatten()
        .filter_map(|signal| {
            let key = SeriesKey {
                bus_id: frame.bus_id,
                can_id: frame.can_id,
                is_extended: frame.is_extended,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_driver_is_idle_and_ticks_no_frames() {
        let mut driver = PlaybackDriver::default();
        let tick = driver.tick(Instant::now()).unwrap();

        assert!(tick.frames.is_empty());
        assert!(tick.decoded.is_empty());
        assert_eq!(driver.session.load, LoadState::Idle);
    }
}
