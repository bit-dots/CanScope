mod chart;
mod command;
mod dbc;
mod frames;
mod mode;
mod panel;
mod persistence;
mod playback;
mod project;
mod session;
mod settings;
mod source;
mod state;
mod tasks;

pub use canscope_dbc::DecodedSignal;
pub use canscope_playback::{LoopScope, PlaybackFrame, PlaybackMode};
pub use chart::{
    ChartSignalRef, ChartViewState, ChartWindowState, LaneMode, MAX_SPAN_SECS, MIN_SPAN_SECS,
    TimeFormat, XView, YOverride, clamp_range, clamp_span, follow_range, format_axis_tick,
    format_chart_axis_boundary, format_chart_axis_context, format_chart_axis_tick,
    format_chart_axis_unit, format_chart_time, format_time, pan_range, pan_y, zoom_range, zoom_y,
};
pub use command::{Command, DbcCommand, Event, PlaybackCommand};
pub use dbc::{
    ChannelBinding, DbcConflictPolicy, DbcNetworkMessage, DbcNetworkSignal, DbcRegistry,
    DbcRegistryError, DbcResource, DbcSignalGroup,
};
pub use frames::{
    FrameDirection, FrameFilter, FramePage, FrameRow, FrameTimeFormat, FrameType,
    format_frame_time, logical_bus_id, matches_frame_filter, matches_frame_filter_with_time,
    matches_trace_filter_with_time, parse_can_id,
};
pub use mode::WorkMode;
pub use panel::{PanelId, PanelKind, PanelRect, PanelSize, PanelWindow, SnapState};
pub use persistence::{UI_LAYOUT_VERSION, UiLayout};
pub use playback::{
    DecodedSample, PlaybackDriver, PlaybackDriverError, PlaybackTick, PlaylistEntrySnapshot,
    SourceQuerySnapshot,
};
pub use project::{
    ChartSignalJson, ChartViewJson, DbcBinding, FileChannelMapping, FilterConfigJson,
    PanelLayoutJson, PlaylistEntryJson, ProjectConfig, RecentProjectEntry, SourceChannelMapping,
    UiLayoutJson,
};
pub use session::{
    LoadState, PlaybackSnapshot, PlaybackStatus, ProjectState, SessionMetadata, SessionSnapshot,
    SessionState,
};
pub use settings::{
    AppSettings, CacheSettings, FRAME_DATA_COLUMN_MAX_WIDTH, FrameColumn, FrameSettings,
    LogSettings, ThemePreference,
};
pub use source::{AscSource, FrameSource};
pub use state::{AppState, ProjectInfo, UiState};
pub use tasks::{IndexTaskMessage, start_asc_index_task};
