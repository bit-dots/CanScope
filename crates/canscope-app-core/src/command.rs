use canscope_chartdata::SeriesKey;

use crate::{ChartSignalRef, LaneMode, PanelId, PanelKind, PanelRect, SnapState, TimeFormat};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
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
    PanelOpened(PanelId),
    PanelClosed(PanelId),
    PanelFocused(PanelId),
    PanelChanged(PanelId),
    SidebarChanged,
    SignalVisibilityChanged(SeriesKey),
    ChartSignalsChanged,
    ChartViewChanged(PanelId),
}
