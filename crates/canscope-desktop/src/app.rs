use canscope_app_core::{
    AppState, ChartWindowState, Command, PanelKind, UI_LAYOUT_VERSION, UiLayout,
};
use eframe::{App, CreationContext, Frame};
use std::sync::Arc;
use std::time::Instant;
use wgpu::TextureFormat;

use crate::bench::{BenchConfig, BenchRun};
use crate::data::client::ChartDataClient;
use crate::data::synthetic::SyntheticRuntime;
use crate::{config, fonts, theme, ui};

pub struct CanScopeApp {
    state: AppState,
    synthetic: SyntheticRuntime,
    chart_client: ChartDataClient,
    target_format: TextureFormat,
    bench: Option<BenchRun>,
}

impl CanScopeApp {
    pub fn new(cc: &CreationContext<'_>, bench_config: Option<BenchConfig>) -> Self {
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
            state.chart = layout.chart.or_else(|| {
                state
                    .panels
                    .iter()
                    .any(|panel| panel.kind == PanelKind::Chart)
                    .then(ChartWindowState::default)
            });
        }
        let series_count = bench_config.map_or_else(
            || {
                std::env::var("CANSCOPE_BENCH_SERIES")
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(8)
                    .clamp(1, 100)
            },
            |config| config.series_count,
        );
        let rate = bench_config.map_or_else(
            || {
                std::env::var("CANSCOPE_BENCH_RATE")
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(100.0)
            },
            |config| config.rate_hz,
        );
        let bench = bench_config.map(BenchRun::new);
        if bench.is_some()
            && !state
                .panels
                .iter()
                .any(|panel| panel.kind == PanelKind::Chart)
        {
            state.apply(Command::OpenPanel(PanelKind::Chart));
        }
        if bench.is_some() {
            if let Some(panel) = state
                .panels
                .iter_mut()
                .find(|panel| panel.kind == PanelKind::Chart)
            {
                panel.visible = true;
                panel.minimized = false;
            }
        }
        let metrics = bench.as_ref().map(|run| Arc::clone(&run.metrics));
        let history_seconds = if bench.is_some() { 60.0 } else { 0.0 };
        let synthetic = SyntheticRuntime::start_with_context(
            series_count,
            rate,
            history_seconds,
            cc.egui_ctx.clone(),
        );
        ensure_chart_signals(&mut state, &synthetic.signals);
        let chart_client =
            ChartDataClient::new(synthetic.store.clone(), synthetic.signals.clone(), metrics);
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
            bench,
        }
    }
}

impl App for CanScopeApp {
    fn ui(&mut self, root: &mut egui::Ui, frame: &mut Frame) {
        if let Some(bench) = &self.bench
            && bench.complete()
        {
            if let Some(report) = self.bench.as_mut().and_then(BenchRun::take_report) {
                println!("{report}");
            }
            root.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let frame_started = Instant::now();
        ensure_chart_signals(&mut self.state, &self.synthetic.signals);
        let latest = self.synthetic.latest_timestamp();
        self.target_format = frame
            .wgpu_render_state()
            .map_or(self.target_format, |render_state| {
                render_state.target_format
            });
        if let Some(delta_frac) = self
            .bench
            .as_ref()
            .and_then(BenchRun::interactive_x_range_delta)
            && apply_bench_x_range_change(&mut self.state, latest, delta_frac)
            && let Some(bench) = &self.bench
        {
            bench.metrics.record_interactive_x_range_change();
        }
        ui::ribbon::render(root, &mut self.state);
        let time_format = self
            .state
            .chart
            .as_ref()
            .map(|chart| chart.view.time_format)
            .unwrap_or_default();
        ui::statusbar::render(root, latest, time_format, &self.chart_client);
        ui::sidebar::render(root, &mut self.state, &self.synthetic);
        ui::workspace::render(
            root,
            &mut self.state,
            &mut self.chart_client,
            latest,
            self.target_format,
        );
        if let Some(bench) = &mut self.bench {
            bench.record_frame(frame_started.elapsed());
            root.ctx().request_repaint();
        }
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        if self.bench.is_some() {
            return;
        }
        let layout = UiLayout {
            version: UI_LAYOUT_VERSION,
            panels: self.state.panels.clone(),
            sidebar: self.state.ui.clone(),
            chart: self.state.chart.clone(),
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

fn apply_bench_x_range_change(state: &mut AppState, latest_secs: f64, delta_frac: f64) -> bool {
    let Some(panel_id) = state
        .panels
        .iter()
        .find(|panel| panel.kind == PanelKind::Chart)
        .map(|panel| panel.id)
    else {
        return false;
    };
    let previous_revision = state.chart.as_ref().map(|chart| chart.view.revision);
    state.apply(Command::PanX {
        panel: panel_id,
        delta_frac,
        latest_secs,
    });
    state
        .chart
        .as_ref()
        .is_some_and(|chart| Some(chart.view.revision) != previous_revision)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_x_range_change_applies_a_manual_pan() {
        let mut state = AppState::default();
        state.apply(Command::OpenPanel(PanelKind::Chart));
        let original = state.chart.as_ref().unwrap().view.x_range(120.0);

        assert!(apply_bench_x_range_change(&mut state, 120.0, 0.05));
        let view = &state.chart.as_ref().unwrap().view;
        assert!(matches!(view.x, canscope_app_core::XView::Manual { .. }));
        assert_ne!(view.x_range(120.0), original);
    }
}
