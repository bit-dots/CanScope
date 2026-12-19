use std::collections::BTreeSet;
use std::path::PathBuf;

use canscope_chartdata::SeriesKey;
use canscope_playback::PlaylistEngine;
use serde::{Deserialize, Serialize};

use crate::{DbcRegistry, FrameFilter, ProjectConfig, source::AscSource};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub state: PlaybackStatus,
    pub current_time: Option<f64>,
    pub progress: Option<f64>,
    pub speed: f64,
    pub loop_enabled: bool,
    pub frame_count: u64,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            state: PlaybackStatus::Stopped,
            current_time: None,
            progress: None,
            speed: 1.0,
            loop_enabled: false,
            frame_count: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionMetadata {
    pub total_duration: Option<f64>,
    pub total_frames: Option<u64>,
    pub enabled_files: usize,
    pub time_origin: f64,
    pub start_time: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum LoadState {
    #[default]
    Idle,
    Indexing {
        indexed_frames: u64,
        current_file: String,
        current_index: u64,
        total_files: u64,
    },
    Ready,
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectState {
    pub config: ProjectConfig,
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionSnapshot {
    pub project: ProjectState,
    pub filter: FrameFilter,
    pub source_meta: SessionMetadata,
    pub playback: PlaybackSnapshot,
    pub load: LoadState,
    pub revision: u64,
}

pub struct SessionState {
    pub project: ProjectState,
    pub engine: Option<PlaylistEngine<AscSource>>,
    pub dbc: DbcRegistry,
    pub filter: FrameFilter,
    pub source_meta: SessionMetadata,
    pub playback: PlaybackSnapshot,
    pub load: LoadState,
    pub chart_signals: BTreeSet<SeriesKey>,
    pub revision: u64,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            project: ProjectState::default(),
            engine: None,
            dbc: DbcRegistry::default(),
            filter: FrameFilter::default(),
            source_meta: SessionMetadata::default(),
            playback: PlaybackSnapshot::default(),
            load: LoadState::Idle,
            chart_signals: BTreeSet::new(),
            revision: 0,
        }
    }
}

impl SessionState {
    pub fn snapshot(&self) -> SessionSnapshot {
        SessionSnapshot {
            project: self.project.clone(),
            filter: self.filter.clone(),
            source_meta: self.source_meta.clone(),
            playback: self.playback.clone(),
            load: self.load.clone(),
            revision: self.revision,
        }
    }
}
