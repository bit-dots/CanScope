use canscope_chartdata::SeriesKey;

use crate::{PanelId, PanelKind, PanelRect, SnapState};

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    PanelOpened(PanelId),
    PanelClosed(PanelId),
    PanelFocused(PanelId),
    PanelChanged(PanelId),
    SidebarChanged,
    SignalVisibilityChanged(SeriesKey),
}
