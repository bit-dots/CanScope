use crate::{
    ChartWindowState, Command, Event, PanelId, PanelKind, PanelRect, PanelSize, PanelWindow,
    SnapState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub name: String,
}

impl Default for ProjectInfo {
    fn default() -> Self {
        Self {
            name: "未命名工程".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UiState {
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 240.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppState {
    pub project: ProjectInfo,
    pub ui: UiState,
    pub panels: Vec<PanelWindow>,
    pub chart: Option<ChartWindowState>,
    pub next_panel_id: u64,
    pub workspace: PanelRect,
    pub revision: u64,
}

impl AppState {
    pub fn apply(&mut self, command: Command) -> Event {
        match command {
            Command::OpenPanel(kind) => {
                if kind == PanelKind::Chart {
                    if let Some(existing_id) = self
                        .panels
                        .iter()
                        .find(|panel| panel.kind == PanelKind::Chart)
                        .map(|panel| panel.id)
                    {
                        self.bring_to_front(existing_id);
                        self.revision = self.revision.saturating_add(1);
                        return Event::PanelFocused(existing_id);
                    }
                    let id = self.allocate_panel_id();
                    let z = self.next_z();
                    let rect = default_panel_rect(&self.workspace);
                    self.panels.push(PanelWindow {
                        id,
                        kind,
                        title: "曲线".to_string(),
                        rect,
                        z,
                        visible: true,
                        minimized: false,
                        snap: SnapState::Floating,
                        pre_max: None,
                        pre_snap: None,
                        min_size: PanelSize {
                            width: 320.0,
                            height: 240.0,
                        },
                    });
                    self.chart = Some(ChartWindowState::default());
                    self.revision = self.revision.saturating_add(1);
                    Event::PanelOpened(id)
                } else {
                    let id = self.allocate_panel_id();
                    let z = self.next_z();
                    self.panels.push(PanelWindow {
                        id,
                        kind,
                        title: match kind {
                            PanelKind::Resource => "资源".to_string(),
                            PanelKind::Placeholder => "面板".to_string(),
                            PanelKind::Chart => "曲线".to_string(),
                        },
                        rect: default_panel_rect(&self.workspace),
                        z,
                        visible: true,
                        minimized: false,
                        snap: SnapState::Floating,
                        pre_max: None,
                        pre_snap: None,
                        min_size: PanelSize {
                            width: 240.0,
                            height: 180.0,
                        },
                    });
                    self.revision = self.revision.saturating_add(1);
                    Event::PanelOpened(id)
                }
            }
            Command::ClosePanel(id) => {
                if let Some(index) = self.panels.iter().position(|panel| panel.id == id) {
                    if self.panels[index].kind == PanelKind::Chart {
                        self.chart = None;
                    }
                    self.panels.remove(index);
                    self.revision = self.revision.saturating_add(1);
                    Event::PanelClosed(id)
                } else {
                    Event::PanelClosed(id)
                }
            }
            Command::FocusPanel(id) => {
                self.bring_to_front(id);
                self.revision = self.revision.saturating_add(1);
                Event::PanelFocused(id)
            }
            Command::SetPanelRect { id, rect } => {
                if let Some(panel) = self.panel_mut(id) {
                    panel.rect = rect;
                    self.revision = self.revision.saturating_add(1);
                }
                Event::PanelChanged(id)
            }
            Command::SetPanelSnap {
                id,
                snap,
                pre_max,
                pre_snap,
            } => {
                if let Some(panel) = self.panel_mut(id) {
                    panel.snap = snap;
                    panel.pre_max = pre_max;
                    panel.pre_snap = pre_snap;
                    self.revision = self.revision.saturating_add(1);
                }
                Event::PanelChanged(id)
            }
            Command::SetPanelMinimized { id, minimized } => {
                if let Some(panel) = self.panel_mut(id) {
                    panel.minimized = minimized;
                    self.revision = self.revision.saturating_add(1);
                }
                Event::PanelChanged(id)
            }
            Command::ToggleSidebar => {
                self.ui.sidebar_visible = !self.ui.sidebar_visible;
                self.revision = self.revision.saturating_add(1);
                Event::SidebarChanged
            }
            Command::SetSidebarWidth(width) => {
                self.ui.sidebar_width = width.clamp(180.0, 400.0);
                self.revision = self.revision.saturating_add(1);
                Event::SidebarChanged
            }
            Command::ToggleSignalVisible(key) => {
                if let Some(chart) = &mut self.chart {
                    if chart.visible.contains(&key) {
                        chart.visible.remove(&key);
                    } else {
                        chart.visible.insert(key.clone());
                    }
                    self.revision = self.revision.saturating_add(1);
                }
                Event::SignalVisibilityChanged(key)
            }
            Command::SetChartSignals(signals) => {
                if let Some(chart) = &mut self.chart {
                    chart.visible = signals.iter().map(|signal| signal.key.clone()).collect();
                    chart.signals = signals;
                    self.revision = self.revision.saturating_add(1);
                }
                Event::ChartSignalsChanged
            }
        }
    }

    pub fn panel_mut(&mut self, id: PanelId) -> Option<&mut PanelWindow> {
        self.panels.iter_mut().find(|panel| panel.id == id)
    }

    pub fn bring_to_front(&mut self, id: PanelId) {
        if self.panels.iter().any(|panel| panel.id == id) {
            let z = self.next_z();
            if let Some(target) = self.panels.iter_mut().find(|panel| panel.id == id) {
                target.z = z;
            }
        }
    }

    pub fn allocate_panel_id(&mut self) -> PanelId {
        self.next_panel_id = self.next_panel_id.saturating_add(1);
        PanelId(self.next_panel_id)
    }

    fn next_z(&self) -> i32 {
        self.panels
            .iter()
            .map(|panel| panel.z)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }
}

fn default_panel_rect(workspace: &PanelRect) -> PanelRect {
    let width = (workspace.width * 0.72).clamp(320.0, 900.0);
    let height = (workspace.height * 0.72).clamp(240.0, 700.0);
    PanelRect {
        x: workspace.x + (workspace.width - width) * 0.5,
        y: workspace.y + (workspace.height - height) * 0.5,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_app_state_is_consistent() {
        let state = AppState::default();
        assert_eq!(state.project.name, "未命名工程");
        assert!(state.ui.sidebar_visible);
        assert_eq!(state.ui.sidebar_width, 240.0);
        assert_eq!(state.revision, 0);
    }

    #[test]
    fn opening_chart_is_limited_to_one_instance() {
        let mut state = AppState::default();
        state.workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);

        let first = state.apply(Command::OpenPanel(PanelKind::Chart));
        let first_id = match first {
            Event::PanelOpened(id) => id,
            other => panic!("unexpected event: {other:?}"),
        };
        let second = state.apply(Command::OpenPanel(PanelKind::Chart));
        assert_eq!(second, Event::PanelFocused(first_id));
        assert_eq!(state.panels.len(), 1);
        assert_eq!(state.panels[0].kind, PanelKind::Chart);
    }

    #[test]
    fn close_chart_clears_chart_state() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;
        state.apply(Command::ClosePanel(id));

        assert!(state.chart.is_none());
        assert!(state.panels.is_empty());
    }

    #[test]
    fn sidebar_width_is_clamped() {
        let mut state = AppState::default();
        state.apply(Command::SetSidebarWidth(100.0));
        assert_eq!(state.ui.sidebar_width, 180.0);
        state.apply(Command::SetSidebarWidth(500.0));
        assert_eq!(state.ui.sidebar_width, 400.0);
    }

    #[test]
    fn geometry_commands_increment_revision() {
        let mut state = AppState::default();
        state.workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;
        let revision_before = state.revision;

        state.apply(Command::SetPanelRect {
            id,
            rect: PanelRect::new(20.0, 30.0, 500.0, 400.0),
        });
        assert!(state.revision > revision_before);
    }

    #[test]
    fn setting_chart_signals_initializes_visibility_and_revision() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let key = crate::ChartSignalRef {
            key: canscope_chartdata::SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: "test".into(),
            },
            name: "test".to_string(),
            unit: "V".to_string(),
            color: [255, 0, 0, 255],
        };
        let revision_before = state.revision;

        assert_eq!(
            state.apply(Command::SetChartSignals(vec![key.clone()])),
            Event::ChartSignalsChanged
        );

        let chart = state.chart.as_ref().unwrap();
        assert_eq!(chart.signals, vec![key.clone()]);
        assert!(chart.visible.contains(&key.key));
        assert!(state.revision > revision_before);
    }

    #[test]
    fn snapping_back_to_floating_clears_snap_state() {
        let mut state = AppState::default();
        state.workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        state.apply(Command::SetPanelSnap {
            id,
            snap: SnapState::Left,
            pre_max: None,
            pre_snap: Some(PanelRect::new(100.0, 100.0, 500.0, 400.0)),
        });
        state.apply(Command::SetPanelSnap {
            id,
            snap: SnapState::Floating,
            pre_max: None,
            pre_snap: None,
        });

        let panel = state.panel_mut(id).unwrap();
        assert_eq!(panel.snap, SnapState::Floating);
        assert_eq!(panel.pre_max, None);
        assert_eq!(panel.pre_snap, None);
    }

    #[test]
    fn max_and_snap_restore_rect_fields_remain_separate() {
        let mut state = AppState::default();
        state.workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;
        let snapped_before = PanelRect::new(100.0, 100.0, 500.0, 400.0);
        let maximized_before = PanelRect::new(150.0, 120.0, 600.0, 450.0);

        state.apply(Command::SetPanelSnap {
            id,
            snap: SnapState::Left,
            pre_max: None,
            pre_snap: Some(snapped_before),
        });
        state.apply(Command::SetPanelSnap {
            id,
            snap: SnapState::Maximized,
            pre_max: Some(maximized_before),
            pre_snap: None,
        });

        let panel = state.panel_mut(id).unwrap();
        assert_eq!(panel.pre_max, Some(maximized_before));
        assert_eq!(panel.pre_snap, None);
    }
}
