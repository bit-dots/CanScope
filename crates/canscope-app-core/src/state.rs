use crate::{
    AppSettings, ChartViewState, ChartWindowState, Command, Event, PanelId, PanelKind, PanelRect,
    PanelSize, PanelWindow, SessionSnapshot, SnapState, WorkMode, XView, clamp_range, clamp_span,
    pan_range, pan_y, zoom_range, zoom_y,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub name: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

impl Default for ProjectInfo {
    fn default() -> Self {
        Self {
            name: "未命名工程".to_string(),
            path: None,
            dirty: false,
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
    pub session: SessionSnapshot,
    pub settings: AppSettings,
    pub next_panel_id: u64,
    pub workspace: PanelRect,
    pub revision: u64,
    pub work_mode: WorkMode,
}

impl AppState {
    pub fn apply(&mut self, command: Command) -> Event {
        match command {
            Command::SetSessionSnapshot(snapshot) => {
                let mut snapshot = *snapshot;
                if self.session.project.dirty {
                    let mut project = self.session.project.clone();
                    project
                        .config
                        .merge_runtime_owned_fields_from(&snapshot.project.config);
                    snapshot.project = project;
                }
                snapshot.filter = self.session.filter.clone();
                if self.session != snapshot {
                    self.project.name = snapshot.project.config.name.clone();
                    self.project.path = snapshot.project.path.clone();
                    self.project.dirty = snapshot.project.dirty;
                    self.session = snapshot;
                    self.revision = self.revision.saturating_add(1);
                }
                Event::SessionChanged
            }
            Command::SetFrameFilter(filter) => {
                let project_filter = crate::FilterConfigJson {
                    can_id: filter.can_id.clone(),
                    time_start: filter
                        .time_start
                        .map_or_else(String::new, |time| time.to_string()),
                    time_end: filter
                        .time_end
                        .map_or_else(String::new, |time| time.to_string()),
                };
                let mut changed = false;
                if self.session.filter != filter {
                    self.session.filter.clone_from(&filter);
                    self.session.revision = self.session.revision.saturating_add(1);
                    changed = true;
                }
                if self.session.project.config.filters != project_filter {
                    self.session.project.config.filters = project_filter;
                    self.session.project.dirty = true;
                    self.project.dirty = true;
                    changed = true;
                }
                if changed {
                    self.revision = self.revision.saturating_add(1);
                }
                Event::FrameFilterChanged(filter)
            }
            Command::SetProject(project) => {
                let project = *project;
                self.session.project.config = project.clone();
                self.session.project.dirty = true;
                self.project.name = project.name;
                self.project.dirty = true;
                self.revision = self.revision.saturating_add(1);
                Event::ProjectChanged
            }
            Command::SetAppSettings(settings) => {
                self.settings = settings;
                self.revision = self.revision.saturating_add(1);
                Event::SettingsChanged
            }
            Command::Playback(command) => Event::PlaybackCommandRequested(command),
            Command::Dbc(command) => Event::DbcCommandRequested(command),
            Command::OpenPanel(kind) => {
                if matches!(
                    kind,
                    PanelKind::Chart
                        | PanelKind::FrameMonitor
                        | PanelKind::Playback
                        | PanelKind::Resource
                ) {
                    if let Some(existing_id) = self
                        .panels
                        .iter()
                        .find(|panel| panel.kind == kind)
                        .map(|panel| panel.id)
                    {
                        if let Some(panel) = self.panel_mut(existing_id) {
                            panel.visible = true;
                            panel.minimized = false;
                        }
                        self.bring_to_front(existing_id);
                        self.revision = self.revision.saturating_add(1);
                        return Event::PanelFocused(existing_id);
                    }
                    let id = self.allocate_panel_id();
                    let z = self.next_z();
                    let mut rect = default_panel_rect(&self.workspace);
                    if kind == PanelKind::Resource {
                        rect.width = 280.0;
                    }
                    self.panels.push(PanelWindow {
                        id,
                        kind,
                        title: match kind {
                            PanelKind::Chart => "图形曲线".to_string(),
                            PanelKind::FrameMonitor => "报文".to_string(),
                            PanelKind::Playback => "回放".to_string(),
                            PanelKind::Resource => "资源管理器".to_string(),
                            PanelKind::Placeholder => "面板".to_string(),
                        },
                        rect,
                        z,
                        visible: true,
                        minimized: false,
                        snap: if kind == PanelKind::Resource {
                            SnapState::Left
                        } else {
                            SnapState::Floating
                        },
                        pre_max: None,
                        pre_snap: None,
                        min_size: PanelSize {
                            width: if kind == PanelKind::Resource {
                                240.0
                            } else if kind == PanelKind::FrameMonitor {
                                560.0
                            } else {
                                320.0
                            },
                            height: if kind == PanelKind::Playback {
                                150.0
                            } else {
                                240.0
                            },
                        },
                    });
                    if kind == PanelKind::Chart {
                        self.chart = Some(ChartWindowState::default());
                    }
                    self.revision = self.revision.saturating_add(1);
                    Event::PanelOpened(id)
                } else {
                    let id = self.allocate_panel_id();
                    let z = self.next_z();
                    self.panels.push(PanelWindow {
                        id,
                        kind,
                        title: match kind {
                            PanelKind::Resource => "资源管理器".to_string(),
                            PanelKind::Placeholder => "面板".to_string(),
                            PanelKind::Chart => "图形曲线".to_string(),
                            PanelKind::FrameMonitor => "报文".to_string(),
                            PanelKind::Playback => "回放".to_string(),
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
                if let Some(panel) = self.panel_mut(id) {
                    if panel.visible {
                        panel.visible = false;
                        self.revision = self.revision.saturating_add(1);
                    }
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
                self.ui.sidebar_width = width.clamp(240.0, 400.0);
                self.revision = self.revision.saturating_add(1);
                Event::SidebarChanged
            }
            Command::ToggleSignalVisible(key) => {
                if let Some(chart) = &mut self.chart {
                    if chart.visible.contains(&key) {
                        chart.visible.remove(&key);
                        if chart.view.primary_signal.as_ref() == Some(&key) {
                            chart.view.primary_signal = chart.visible.iter().next().cloned();
                        }
                    } else {
                        chart.visible.insert(key.clone());
                        if chart.view.primary_signal.is_none() {
                            chart.view.primary_signal = Some(key.clone());
                        }
                    }
                    chart.view.bump_revision();
                    self.revision = self.revision.saturating_add(1);
                }
                Event::SignalVisibilityChanged(key)
            }
            Command::SetChartSignals(signals) => {
                if let Some(chart) = &mut self.chart {
                    let existing: BTreeSet<_> = chart
                        .signals
                        .iter()
                        .map(|signal| signal.key.clone())
                        .collect();
                    let previous_visible = chart.visible.clone();
                    chart.visible = signals
                        .iter()
                        .filter(|signal| {
                            !existing.contains(&signal.key)
                                || previous_visible.contains(&signal.key)
                        })
                        .map(|signal| signal.key.clone())
                        .collect();
                    if !chart
                        .view
                        .primary_signal
                        .as_ref()
                        .is_some_and(|key| chart.visible.contains(key))
                    {
                        chart.view.primary_signal = signals
                            .iter()
                            .find(|signal| chart.visible.contains(&signal.key))
                            .map(|signal| signal.key.clone());
                    }
                    chart.signals = signals;
                    chart.view.bump_revision();
                    self.revision = self.revision.saturating_add(1);
                }
                Event::ChartSignalsChanged
            }
            Command::TogglePause { panel, latest_secs } => self.update_chart_view(panel, |view| {
                let next_paused = !view.paused;
                let next_x = if next_paused {
                    let (lo, hi) = view.x_range(latest_secs);
                    XView::Manual { lo, hi }
                } else {
                    let span_secs = match view.x {
                        XView::FollowLatest { span_secs, .. } => clamp_span(span_secs),
                        XView::Manual { lo, hi } => clamp_span(hi - lo),
                    };
                    XView::FollowLatest {
                        span_secs,
                        padding_secs: 0.0,
                    }
                };
                let mapping_changed = view.x != next_x;
                view.x = next_x;
                view.paused = next_paused;
                (true, mapping_changed)
            }),
            Command::ZoomX {
                panel,
                anchor_secs,
                factor,
                latest_secs,
            } => self.update_chart_view(panel, |view| {
                if !anchor_secs.is_finite() {
                    return (false, false);
                }
                let range = view.x_range(latest_secs);
                let anchor_frac = ((anchor_secs - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
                let (lo, hi) = zoom_range(range.0, range.1, anchor_frac, factor);
                let next = XView::Manual { lo, hi };
                let changed = view.x != next;
                view.x = next;
                (changed, changed)
            }),
            Command::PanX {
                panel,
                delta_frac,
                latest_secs,
            } => self.update_chart_view(panel, |view| {
                let range = view.x_range(latest_secs);
                let (lo, hi) = pan_range(range.0, range.1, delta_frac);
                let next = XView::Manual { lo, hi };
                let changed = view.x != next;
                view.x = next;
                (changed, changed)
            }),
            Command::SetFollowLatest { panel, span_secs } => {
                self.update_chart_view(panel, |view| {
                    let next = XView::FollowLatest {
                        span_secs: clamp_span(span_secs),
                        padding_secs: 0.0,
                    };
                    let mapping_changed = view.x != next;
                    let changed = mapping_changed || view.paused;
                    view.x = next;
                    view.paused = false;
                    (changed, mapping_changed)
                })
            }
            Command::SetManualX { panel, lo, hi } => self.update_chart_view(panel, |view| {
                let (lo, hi) = clamp_range(lo, hi);
                let next = XView::Manual { lo, hi };
                let changed = view.x != next;
                view.x = next;
                (changed, changed)
            }),
            Command::ZoomY {
                panel,
                key,
                base_range,
                anchor_frac,
                factor,
            } => self.update_persisted_chart_view(panel, |view| {
                let base = view.y.0.get(&key).copied().unwrap_or(base_range);
                let (lo, hi) = zoom_y(base, anchor_frac, factor);
                let next = (lo, hi);
                let changed = view.y_auto_fit || view.y.0.get(&key) != Some(&next);
                view.y_auto_fit = false;
                view.y.0.insert(key, next);
                (changed, changed)
            }),
            Command::PanY {
                panel,
                key,
                base_range,
                delta_frac,
            } => self.update_persisted_chart_view(panel, |view| {
                let base = view.y.0.get(&key).copied().unwrap_or(base_range);
                let (lo, hi) = pan_y(base, delta_frac);
                let next = (lo, hi);
                let changed = view.y_auto_fit || view.y.0.get(&key) != Some(&next);
                view.y_auto_fit = false;
                view.y.0.insert(key, next);
                (changed, changed)
            }),
            Command::ClearYOverride { panel, key } => {
                self.update_persisted_chart_view(panel, |view| {
                    let clear_all = key.is_none();
                    let changed = match key {
                        Some(key) => view.y.0.remove(&key).is_some(),
                        None if !view.y.0.is_empty() => {
                            view.y.0.clear();
                            true
                        }
                        None => false,
                    };
                    let can_auto_fit = clear_all || view.y.0.is_empty();
                    let changed = changed || (can_auto_fit && !view.y_auto_fit);
                    if can_auto_fit {
                        view.y_auto_fit = true;
                    }
                    (changed, changed)
                })
            }
            Command::SetLaneMode { panel, mode } => {
                self.update_persisted_chart_view(panel, |view| {
                    let changed = view.lanes != mode;
                    view.lanes = mode;
                    (changed, changed)
                })
            }
            Command::SetChartDisplayOptions {
                panel,
                grid_enabled,
                sample_markers,
                snap_to_samples,
                y_auto_fit,
                y_axis_viewport_width,
            } => self.update_persisted_chart_view(panel, |view| {
                let y_axis_viewport_width = if y_axis_viewport_width.is_finite() {
                    y_axis_viewport_width.clamp(40.0, 160.0)
                } else {
                    56.0
                };
                let changed = view.grid_enabled != grid_enabled
                    || view.sample_markers != sample_markers
                    || view.snap_to_samples != snap_to_samples
                    || view.y_auto_fit != y_auto_fit
                    || view.y_axis_viewport_width != y_axis_viewport_width;
                if y_auto_fit && !view.y_auto_fit {
                    view.y.0.clear();
                }
                view.grid_enabled = grid_enabled;
                view.sample_markers = sample_markers;
                view.snap_to_samples = snap_to_samples;
                view.y_auto_fit = y_auto_fit;
                view.y_axis_viewport_width = y_axis_viewport_width;
                (changed, changed)
            }),
            Command::SetPrimarySignal { panel, key } => {
                let is_chart_panel = self
                    .panels
                    .iter()
                    .any(|window| window.id == panel && window.kind == PanelKind::Chart);
                if is_chart_panel
                    && let Some(chart) = self.chart.as_mut()
                    && chart.visible.contains(&key)
                    && chart.view.primary_signal.as_ref() != Some(&key)
                {
                    chart.view.primary_signal = Some(key);
                    chart.view.bump_revision();
                    self.revision = self.revision.saturating_add(1);
                }
                Event::ChartViewChanged(panel)
            }
            Command::SetCursor { panel, time } => self.update_chart_view(panel, |view| {
                let next = match time {
                    Some(time) if Self::valid_time(time) => Some(time),
                    Some(_) => return (false, false),
                    None => None,
                };
                let changed = view.cursor != next;
                view.cursor = next;
                (changed, false)
            }),
            Command::AddMeasurement { panel, time } => self.update_chart_view(panel, |view| {
                if !Self::valid_time(time) || view.measurements.len() >= 2 {
                    return (false, false);
                }
                view.measurements.push(time);
                (true, false)
            }),
            Command::MoveMeasurement { panel, index, time } => {
                self.update_chart_view(panel, |view| {
                    if !Self::valid_time(time) {
                        return (false, false);
                    }
                    let Some(measurement) = view.measurements.get_mut(index) else {
                        return (false, false);
                    };
                    let changed = *measurement != time;
                    *measurement = time;
                    (changed, false)
                })
            }
            Command::ClearMeasurements { panel } => self.update_chart_view(panel, |view| {
                let changed = !view.measurements.is_empty();
                view.measurements.clear();
                (changed, false)
            }),
            Command::SetTimeFormat { panel, format } => {
                self.update_persisted_chart_view(panel, |view| {
                    let changed = view.time_format != format;
                    view.time_format = format;
                    (changed, false)
                })
            }
        }
    }

    fn update_persisted_chart_view(
        &mut self,
        panel: PanelId,
        update: impl FnOnce(&mut ChartViewState) -> (bool, bool),
    ) -> Event {
        let revision = self.revision;
        let event = self.update_chart_view(panel, update);
        if self.revision != revision {
            if let Some(chart) = &self.chart {
                self.session
                    .project
                    .config
                    .chart_view
                    .get_or_insert_with(Default::default)
                    .update_from_state(&chart.view);
            }
            self.session.project.dirty = true;
            self.project.dirty = true;
        }
        event
    }

    fn update_chart_view(
        &mut self,
        panel: PanelId,
        update: impl FnOnce(&mut ChartViewState) -> (bool, bool),
    ) -> Event {
        let is_chart_panel = self
            .panels
            .iter()
            .any(|window| window.id == panel && window.kind == PanelKind::Chart);
        let mut changed = false;
        if is_chart_panel && let Some(view) = self.chart.as_mut().map(|chart| &mut chart.view) {
            let (did_change, bump_view_revision) = update(view);
            if did_change {
                if bump_view_revision {
                    view.bump_revision();
                }
                changed = true;
            }
        }
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        Event::ChartViewChanged(panel)
    }

    pub fn panel_mut(&mut self, id: PanelId) -> Option<&mut PanelWindow> {
        self.panels.iter_mut().find(|panel| panel.id == id)
    }

    fn valid_time(time_secs: f64) -> bool {
        time_secs.is_finite() && time_secs >= 0.0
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
        assert_eq!(state.work_mode, WorkMode::Offline);
    }

    #[test]
    fn session_refresh_preserves_local_filter_and_dirty_project() {
        let mut state = AppState::default();
        let project = crate::ProjectConfig {
            name: "work".into(),
            ..crate::ProjectConfig::default()
        };
        state.apply(Command::SetProject(Box::new(project)));
        let filter = crate::FrameFilter {
            can_id: "0x123".into(),
            ..crate::FrameFilter::default()
        };
        state.apply(Command::SetFrameFilter(filter.clone()));

        state.apply(Command::SetSessionSnapshot(Box::default()));

        assert_eq!(state.session.project.config.name, "work");
        assert!(state.session.project.dirty);
        assert_eq!(state.session.filter, filter);
    }

    #[test]
    fn persisted_frame_filter_changes_mark_project_dirty() {
        let mut state = AppState::default();
        let filter = crate::FrameFilter {
            can_id: "0x123".into(),
            time_start: Some(1.5),
            ..crate::FrameFilter::default()
        };

        state.apply(Command::SetFrameFilter(filter));

        assert_eq!(
            state.session.project.config.filters,
            crate::FilterConfigJson {
                can_id: "0x123".into(),
                time_start: "1.5".into(),
                time_end: String::new(),
            }
        );
        assert!(state.session.project.dirty);
        assert!(state.project.dirty);
    }

    #[test]
    fn non_persisted_filter_fields_do_not_mark_project_dirty() {
        let mut state = AppState::default();

        state.apply(Command::SetFrameFilter(crate::FrameFilter {
            data_hex: "AA".into(),
            ..crate::FrameFilter::default()
        }));

        assert!(!state.session.project.dirty);
    }

    #[test]
    fn dirty_project_snapshot_merges_runtime_owned_fields() {
        let mut state = AppState::default();
        state.apply(Command::SetProject(Box::new(crate::ProjectConfig {
            name: "work".into(),
            filters: crate::FilterConfigJson {
                can_id: "0x123".into(),
                ..crate::FilterConfigJson::default()
            },
            ..crate::ProjectConfig::default()
        })));
        let snapshot = SessionSnapshot {
            project: crate::ProjectState {
                config: crate::ProjectConfig {
                    name: "runtime copy".into(),
                    dbc_resources: vec!["engine.dbc".into()],
                    channel_ids: vec![2],
                    ..crate::ProjectConfig::default()
                },
                dirty: true,
                ..crate::ProjectState::default()
            },
            ..SessionSnapshot::default()
        };

        state.apply(Command::SetSessionSnapshot(Box::new(snapshot)));

        assert_eq!(state.session.project.config.name, "work");
        assert_eq!(state.session.project.config.filters.can_id, "0x123");
        assert_eq!(
            state.session.project.config.dbc_resources,
            vec!["engine.dbc"]
        );
        assert_eq!(state.session.project.config.channel_ids, vec![2]);
        assert!(state.session.project.dirty);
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
        assert_eq!(state.panels[0].title, "图形曲线");
    }

    #[test]
    fn opening_resource_manager_is_limited_to_one_left_panel() {
        let mut state = AppState::default();
        state.workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);

        let first = state.apply(Command::OpenPanel(PanelKind::Resource));
        let first_id = match first {
            Event::PanelOpened(id) => id,
            other => panic!("unexpected event: {other:?}"),
        };
        let second = state.apply(Command::OpenPanel(PanelKind::Resource));

        assert_eq!(second, Event::PanelFocused(first_id));
        assert_eq!(state.panels.len(), 1);
        assert_eq!(state.panels[0].kind, PanelKind::Resource);
        assert_eq!(state.panels[0].title, "资源管理器");
        assert_eq!(state.panels[0].snap, SnapState::Left);
        assert_eq!(state.panels[0].rect.width, 280.0);
    }

    #[test]
    fn closing_and_reopening_chart_preserves_its_state() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;
        let rect = PanelRect::new(120.0, 80.0, 640.0, 480.0);
        state.panels[0].rect = rect;
        state.panels[0].minimized = true;
        state.chart.as_mut().unwrap().view.paused = true;

        state.apply(Command::ClosePanel(id));

        assert_eq!(state.panels.len(), 1);
        assert!(!state.panels[0].visible);
        assert!(state.chart.as_ref().unwrap().view.paused);

        assert_eq!(
            state.apply(Command::OpenPanel(PanelKind::Chart)),
            Event::PanelFocused(id)
        );
        assert!(state.panels[0].visible);
        assert!(!state.panels[0].minimized);
        assert_eq!(state.panels[0].rect, rect);
        assert!(state.chart.as_ref().unwrap().view.paused);
    }

    #[test]
    fn sidebar_width_is_clamped() {
        let mut state = AppState::default();
        state.apply(Command::SetSidebarWidth(100.0));
        assert_eq!(state.ui.sidebar_width, 240.0);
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
        assert_eq!(chart.view.primary_signal, Some(key.key.clone()));
        assert_eq!(chart.view.revision, 1);
        assert!(state.revision > revision_before);
    }

    #[test]
    fn updating_chart_signal_order_preserves_visibility() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let signals = ["a", "b", "c"].map(|name| crate::ChartSignalRef {
            key: canscope_chartdata::SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: name.into(),
            },
            name: name.into(),
            unit: String::new(),
            color: [255, 0, 0, 255],
        });
        state.apply(Command::SetChartSignals(vec![
            signals[0].clone(),
            signals[1].clone(),
        ]));
        state.apply(Command::ToggleSignalVisible(signals[1].key.clone()));

        state.apply(Command::SetChartSignals(vec![
            signals[1].clone(),
            signals[0].clone(),
            signals[2].clone(),
        ]));

        let chart = state.chart.as_ref().unwrap();
        assert_eq!(
            chart
                .signals
                .iter()
                .map(|signal| signal.key.signal_name.as_ref())
                .collect::<Vec<_>>(),
            ["b", "a", "c"]
        );
        assert!(!chart.visible.contains(&signals[1].key));
        assert!(chart.visible.contains(&signals[0].key));
        assert!(chart.visible.contains(&signals[2].key));
    }

    #[test]
    fn primary_signal_tracks_visibility_and_selection_commands() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;
        let signals = ["a", "b"].map(|name| crate::ChartSignalRef {
            key: canscope_chartdata::SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: name.into(),
            },
            name: name.into(),
            unit: "V".into(),
            color: [255, 0, 0, 255],
        });
        let first = signals[0].key.clone();
        let second = signals[1].key.clone();
        state.apply(Command::SetChartSignals(signals.into()));
        assert_eq!(
            state.chart.as_ref().unwrap().view.primary_signal,
            Some(first.clone())
        );

        state.apply(Command::SetPrimarySignal {
            panel: id,
            key: second.clone(),
        });
        assert_eq!(
            state.chart.as_ref().unwrap().view.primary_signal,
            Some(second.clone())
        );

        state.apply(Command::ToggleSignalVisible(second));
        assert_eq!(
            state.chart.as_ref().unwrap().view.primary_signal,
            Some(first)
        );
    }

    #[test]
    fn chart_view_commands_freeze_then_resume_and_increment_view_revision() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        assert_eq!(
            state.apply(Command::TogglePause {
                panel: id,
                latest_secs: 120.0,
            }),
            Event::ChartViewChanged(id)
        );
        let chart = state.chart.as_ref().unwrap();
        assert!(chart.view.paused);
        assert_eq!(
            chart.view.x,
            XView::Manual {
                lo: 60.0,
                hi: 120.0
            }
        );
        assert_eq!(chart.view.revision, 1);

        state.apply(Command::TogglePause {
            panel: id,
            latest_secs: 140.0,
        });
        let chart = state.chart.as_ref().unwrap();
        assert!(!chart.view.paused);
        assert_eq!(
            chart.view.x,
            XView::FollowLatest {
                span_secs: 60.0,
                padding_secs: 0.0,
            }
        );
        assert_eq!(chart.view.revision, 2);
    }

    #[test]
    fn chart_display_options_update_the_view_and_mark_project_dirty() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        state.apply(Command::SetChartDisplayOptions {
            panel: id,
            grid_enabled: false,
            sample_markers: true,
            snap_to_samples: false,
            y_auto_fit: false,
            y_axis_viewport_width: 120.0,
        });

        let view = &state.chart.as_ref().unwrap().view;
        assert!(!view.grid_enabled);
        assert!(view.sample_markers);
        assert!(!view.snap_to_samples);
        assert!(!view.y_auto_fit);
        assert_eq!(view.y_axis_viewport_width, 120.0);
        assert_eq!(view.revision, 1);
        assert!(state.session.project.dirty);
        assert!(state.project.dirty);

        let project_view = state
            .session
            .project
            .config
            .chart_view
            .as_ref()
            .unwrap()
            .clone();
        assert!(!project_view.grid_enabled);
        assert!(project_view.sample_markers);
        assert!(!project_view.snap_to_samples);
        assert!(!project_view.y_auto_fit);
        assert_eq!(project_view.y_axis_viewport_width, 120.0);

        state.apply(Command::ClosePanel(id));
        assert!(state.chart.is_some());
        assert!(!state.panels[0].visible);
        assert_eq!(
            state.session.project.config.chart_view.as_ref().unwrap(),
            &project_view
        );
    }

    #[test]
    fn set_follow_latest_preserves_requested_span() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        state.apply(Command::SetFollowLatest {
            panel: id,
            span_secs: 30.0,
        });

        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::FollowLatest {
                span_secs: 30.0,
                padding_secs: 0.0,
            }
        );

        state.apply(Command::TogglePause {
            panel: id,
            latest_secs: 120.0,
        });
        assert!(state.chart.as_ref().unwrap().view.paused);
        state.apply(Command::SetFollowLatest {
            panel: id,
            span_secs: 30.0,
        });
        assert!(!state.chart.as_ref().unwrap().view.paused);
    }

    #[test]
    fn chart_view_commands_zoom_and_pan_follow_range_into_manual() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        state.apply(Command::ZoomX {
            panel: id,
            anchor_secs: 70.0,
            factor: 0.5,
            latest_secs: 100.0,
        });
        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::Manual { lo: 55.0, hi: 85.0 }
        );

        state.apply(Command::PanX {
            panel: id,
            delta_frac: 0.5,
            latest_secs: 100.0,
        });
        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::Manual {
                lo: 70.0,
                hi: 100.0
            }
        );
        assert_eq!(state.chart.as_ref().unwrap().view.revision, 2);

        state.apply(Command::TogglePause {
            panel: id,
            latest_secs: 100.0,
        });
        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::Manual {
                lo: 70.0,
                hi: 100.0,
            }
        );
        assert!(state.chart.as_ref().unwrap().view.paused);
        assert_eq!(state.chart.as_ref().unwrap().view.revision, 2);
    }

    #[test]
    fn label_and_overlay_commands_do_not_bump_mapping_revision() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let id = state.panels[0].id;

        state.apply(Command::SetTimeFormat {
            panel: id,
            format: crate::TimeFormat::Absolute,
        });
        state.apply(Command::SetCursor {
            panel: id,
            time: Some(12.0),
        });
        state.apply(Command::AddMeasurement {
            panel: id,
            time: 12.0,
        });

        let view = &state.chart.as_ref().unwrap().view;
        assert_eq!(view.time_format, crate::TimeFormat::Absolute);
        assert_eq!(view.cursor, Some(12.0));
        assert_eq!(view.measurements, vec![12.0]);
        assert_eq!(view.revision, 0);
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
