use canscope_app_core::{AppState, ChartWindowState, PanelKind, UI_LAYOUT_VERSION, UiLayout};
use eframe::{App, CreationContext, Frame};

use crate::data::client::ChartDataClient;
use crate::data::synthetic::SyntheticRuntime;
use crate::{config, fonts, theme, ui};

pub struct CanScopeApp {
    state: AppState,
    synthetic: SyntheticRuntime,
    chart_client: ChartDataClient,
}

impl CanScopeApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        cc.egui_ctx.set_fonts(fonts::load_font_definitions());
        let mut state = AppState::default();
        if let Some(layout) = config::load_layout() {
            state.ui = layout.sidebar;
            state.panels = layout.panels;
            state.next_panel_id = state
                .panels
                .iter()
                .map(|panel| panel.id.0)
                .max()
                .unwrap_or(0);
            state.chart = state
                .panels
                .iter()
                .find(|panel| panel.kind == PanelKind::Chart)
                .map(|_| ChartWindowState::default());
        }
        let series_count = std::env::var("CANSCOPE_BENCH_SERIES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(8)
            .clamp(1, 100);
        let rate = std::env::var("CANSCOPE_BENCH_RATE")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(100.0);
        let synthetic = SyntheticRuntime::start(series_count, rate);
        if let Some(chart) = &mut state.chart {
            chart.signals = synthetic.signals.clone();
            chart.visible = synthetic
                .signals
                .iter()
                .map(|signal| signal.key.clone())
                .collect();
        } else if state
            .panels
            .iter()
            .any(|panel| panel.kind == PanelKind::Chart)
        {
            let mut chart = ChartWindowState::default();
            chart.signals = synthetic.signals.clone();
            chart.visible = synthetic
                .signals
                .iter()
                .map(|signal| signal.key.clone())
                .collect();
            state.chart = Some(chart);
        }
        let chart_client = ChartDataClient::new(synthetic.store.clone(), synthetic.signals.clone());
        Self {
            state,
            synthetic,
            chart_client,
        }
    }
}

impl App for CanScopeApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut Frame) {
        if self
            .state
            .panels
            .iter()
            .any(|panel| panel.kind == PanelKind::Chart)
        {
            let chart = self
                .state
                .chart
                .get_or_insert_with(ChartWindowState::default);
            if chart.signals.is_empty() {
                chart.signals = self.synthetic.signals.clone();
                chart.visible = self
                    .synthetic
                    .signals
                    .iter()
                    .map(|signal| signal.key.clone())
                    .collect();
            }
        }
        ui::ribbon::render(root, &mut self.state);
        ui::statusbar::render(root, &self.synthetic, &self.chart_client);
        ui::sidebar::render(root, &mut self.state, &self.synthetic);
        ui::workspace::render(root, &mut self.state, &mut self.chart_client);
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        let layout = UiLayout {
            version: UI_LAYOUT_VERSION,
            panels: self.state.panels.clone(),
            sidebar: self.state.ui.clone(),
        };
        if !config::save_layout(&layout) {
            tracing::warn!("failed to save UI layout");
        }
    }
}
