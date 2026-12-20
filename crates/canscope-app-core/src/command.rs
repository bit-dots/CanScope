use canscope_chartdata::SeriesKey;
use canscope_playback::{LoopScope, PlaybackMode, PlaybackSpeed};
use std::path::PathBuf;

use crate::{
    AppSettings, ChartSignalRef, DbcConflictPolicy, FrameFilter, LaneMode, PanelId, PanelKind,
    PanelRect, ProjectConfig, SessionSnapshot, SnapState, SourceChannelMapping, TimeFormat,
};

#[derive(Clone, Debug, PartialEq)]
pub enum PlaybackCommand {
    Play,
    Pause,
    Stop,
    Seek {
        timestamp: f64,
    },
    StepForward,
    StepBack,
    SetSpeed(PlaybackSpeed),
    SetLoop(bool),
    SetPlaybackMode(PlaybackMode),
    SetLoopScope(LoopScope),
    OpenFileDialog,
    OpenFolderDialog,
    AddFiles(Vec<PathBuf>),
    RemovePlaylistEntries(Vec<usize>),
    ReorderPlaylistEntry {
        from: usize,
        to: usize,
    },
    SetPlaylistEntryEnabled {
        index: usize,
        enabled: bool,
    },
    SetPlaylistEntryOffsets {
        index: usize,
        start: f64,
        end: Option<f64>,
    },
    SetFileChannelMapping {
        file_path: String,
        mappings: Vec<SourceChannelMapping>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DbcCommand {
    OpenFileDialog,
    Import(PathBuf),
    Remove(PathBuf),
    SetChannelBindings {
        bus_id: u8,
        enabled: bool,
        paths: Vec<PathBuf>,
    },
    RemoveChannel(u8),
    SetConflictPolicy(DbcConflictPolicy),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    SetSessionSnapshot(Box<SessionSnapshot>),
    SetFrameFilter(FrameFilter),
    SetProject(Box<ProjectConfig>),
    SetAppSettings(AppSettings),
    Playback(PlaybackCommand),
    Dbc(DbcCommand),
    OpenPanel(PanelKind),
    ClosePanel(PanelId),
    FocusPanel(PanelId),
    SetPanelRect {
        id: PanelId,
        rect: PanelRect,
    },
    SetPanelSnap {
        id: PanelId,
        snap: SnapState,
        pre_max: Option<PanelRect>,
        pre_snap: Option<PanelRect>,
    },
    SetPanelMinimized {
        id: PanelId,
        minimized: bool,
    },
    ToggleSidebar,
    SetSidebarWidth(f32),
    ToggleSignalVisible(SeriesKey),
    SetChartSignals(Vec<ChartSignalRef>),
    TogglePause {
        panel: PanelId,
        latest_secs: f64,
    },
    ZoomX {
        panel: PanelId,
        anchor_secs: f64,
        factor: f64,
        latest_secs: f64,
    },
    PanX {
        panel: PanelId,
        delta_frac: f64,
        latest_secs: f64,
    },
    SetFollowLatest {
        panel: PanelId,
        span_secs: f64,
    },
    SetManualX {
        panel: PanelId,
        lo: f64,
        hi: f64,
    },
    ZoomY {
        panel: PanelId,
        key: SeriesKey,
        base_range: (f64, f64),
        anchor_frac: f64,
        factor: f64,
    },
    PanY {
        panel: PanelId,
        key: SeriesKey,
        base_range: (f64, f64),
        delta_frac: f64,
    },
    ClearYOverride {
        panel: PanelId,
        key: Option<SeriesKey>,
    },
    SetLaneMode {
        panel: PanelId,
        mode: LaneMode,
    },
    SetChartDisplayOptions {
        panel: PanelId,
        grid_enabled: bool,
        sample_markers: bool,
        snap_to_samples: bool,
        y_auto_fit: bool,
        y_axis_viewport_width: f32,
    },
    SetPrimarySignal {
        panel: PanelId,
        key: SeriesKey,
    },
    SetCursor {
        panel: PanelId,
        time: Option<f64>,
    },
    AddMeasurement {
        panel: PanelId,
        time: f64,
    },
    MoveMeasurement {
        panel: PanelId,
        index: usize,
        time: f64,
    },
    ClearMeasurements {
        panel: PanelId,
    },
    SetTimeFormat {
        panel: PanelId,
        format: TimeFormat,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    SessionChanged,
    ProjectChanged,
    NewProjectRequested,
    OpenProjectRequested,
    SaveProjectRequested,
    SaveProjectAsRequested,
    ExportRuntimeLogsRequested,
    SettingsRequested,
    SettingsChanged,
    FrameFilterChanged(FrameFilter),
    PlaybackCommandRequested(PlaybackCommand),
    DbcCommandRequested(DbcCommand),
    PanelOpened(PanelId),
    PanelClosed(PanelId),
    PanelFocused(PanelId),
    PanelChanged(PanelId),
    SidebarChanged,
    SignalVisibilityChanged(SeriesKey),
    ChartSignalsChanged,
    ChartViewChanged(PanelId),
}
