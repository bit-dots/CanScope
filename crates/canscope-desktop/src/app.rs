use canscope_app_core::{
    AppState, ChartWindowState, Command, PanelKind, UI_LAYOUT_VERSION, UiLayout,
};
use eframe::{App, CreationContext, Frame};
use wgpu::TextureFormat;

use crate::data::client::ChartDataClient;
use crate::data::synthetic::SyntheticRuntime;
use crate::{config, fonts, theme, ui};

pub struct CanScopeApp {
    state: AppState,
    synthetic: SyntheticRuntime,
    chart_client: ChartDataClient,
    target_format: TextureFormat,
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
        ensure_chart_signals(&mut state, &synthetic.signals);
        let chart_client = ChartDataClient::new(synthetic.store.clone(), synthetic.signals.clone());
        let target_format = cc
            .wgpu_render_state
            .as_ref()
            .expect("CanScope requires the WGPU renderer")
            .target_format;
        Self {
            state,
            synthetic,
            chart_client,
            target_format,
        }
    }
}

impl App for CanScopeApp {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut Frame) {
        ensure_chart_signals(&mut self.state, &self.synthetic.signals);
        let latest = self.synthetic.latest_timestamp();
        ui::ribbon::render(root, &mut self.state);
        ui::statusbar::render(root, latest, &self.chart_client);
        ui::sidebar::render(root, &mut self.state, &self.synthetic);
        ui::workspace::render(
            root,
            &mut self.state,
            &mut self.chart_client,
            latest,
            self.target_format,
        );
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

fn ensure_chart_signals(state: &mut AppState, signals: &[canscope_app_core::ChartSignalRef]) {
    if state
        .panels
        .iter()
        .any(|panel| panel.kind == PanelKind::Chart)
        && state
            .chart
            .as_ref()
            .is_none_or(|chart| chart.signals.is_empty())
    {
        if state.chart.is_none() {
            state.chart = Some(ChartWindowState::default());
        }
        state.apply(Command::SetChartSignals(signals.to_vec()));
    }
}
