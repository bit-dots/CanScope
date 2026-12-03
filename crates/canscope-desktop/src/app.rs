use canscope_app_core::{
    AppState, ChartWindowState, Command, PanelKind, UI_LAYOUT_VERSION, UiLayout,
};
use eframe::{App, CreationContext, Frame};
use std::sync::Arc;
use std::time::Instant;
use std::{collections::VecDeque, ffi::OsString, path::PathBuf, time::Duration};
use wgpu::TextureFormat;

use crate::bench::{BenchConfig, BenchRun};
use crate::data::client::ChartDataClient;
use crate::data::session_runtime::SessionRuntime;
use crate::data::synthetic::SyntheticRuntime;
use crate::{config, fonts, theme, ui};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupFiles {
    traces: Vec<PathBuf>,
    dbcs: Vec<PathBuf>,
}

impl StartupFiles {
    pub fn from_args(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut files = Self::default();
        for arg in args.into_iter().skip(1) {
            let path = PathBuf::from(arg);
            match path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("asc" | "csv") => files.traces.push(path),
                Some("dbc") => files.dbcs.push(path),
                _ => {}
            }
        }
        files
    }
}

pub struct CanScopeApp {
    state: AppState,
    synthetic: Option<SyntheticRuntime>,
    session: SessionRuntime,
    chart_client: ChartDataClient,
    target_format: TextureFormat,
    bench: Option<BenchRun>,
    startup_traces: VecDeque<PathBuf>,
    startup_playback_pending: bool,
}

impl CanScopeApp {
    pub fn new(
        cc: &CreationContext<'_>,
        bench_config: Option<BenchConfig>,
        startup_files: StartupFiles,
    ) -> Self {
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
        let bench = bench_config.map(BenchRun::new);
        if bench.is_some()
            && !state
                .panels
                .iter()
                .any(|panel| panel.kind == PanelKind::Chart)
        {
            state.apply(Command::OpenPanel(PanelKind::Chart));
        }
        if bench.is_some()
            && let Some(panel) = state
                .panels
                .iter_mut()
                .find(|panel| panel.kind == PanelKind::Chart)
        {
            panel.visible = true;
            panel.minimized = false;
        }
        let metrics = bench.as_ref().map(|run| Arc::clone(&run.metrics));
        let startup_files = if bench.is_some() {
            StartupFiles::default()
        } else {
            startup_files
        };
        let synthetic = bench_config.map(|config| {
            SyntheticRuntime::start_with_context(
                config.series_count,
                config.rate_hz,
                60.0,
                cc.egui_ctx.clone(),
            )
        });
        let mut session = SessionRuntime::default();
        let mut startup_traces: VecDeque<_> = startup_files.traces.into();
        let mut startup_playback_pending = !startup_traces.is_empty();
        let startup_dbc_paths = startup_files.dbcs;
        let mut loaded_dbc_paths = Vec::new();
        for dbc_path in &startup_dbc_paths {
            match session.import_dbc(dbc_path) {
                Ok(()) => loaded_dbc_paths.push(dbc_path.clone()),
                Err(error) => {
                    tracing::error!(path = %dbc_path.display(), error = %error, "failed to load startup DBC");
                }
            }
        }
        if !loaded_dbc_paths.is_empty()
            && let Err(error) = session.bind_dbc(0, true, loaded_dbc_paths)
        {
            tracing::error!(error = %error, "failed to bind startup DBC resources");
        }
        if startup_playback_pending {
            if let Some(cache_dir) = config::cache_dir() {
                if let Some(path) = startup_traces.pop_front() {
                    session.begin_add_asc(path, cache_dir);
                    if !state
                        .panels
                        .iter()
                        .any(|panel| panel.kind == PanelKind::Chart)
                    {
                        state.apply(Command::OpenPanel(PanelKind::Chart));
                    }
                }
            } else {
                tracing::error!("failed to resolve application cache directory");
                startup_traces.clear();
                startup_playback_pending = false;
            }
        }
        let signals = synthetic.as_ref().map_or_else(
            || session.signals().to_vec(),
            |runtime| runtime.signals.clone(),
        );
        ensure_chart_signals(&mut state, &signals);
        let store = synthetic.as_ref().map_or_else(
            || Arc::clone(&session.store),
            |runtime| Arc::clone(&runtime.store),
        );
        let chart_client = ChartDataClient::new(store, signals, metrics);
        let target_format = cc
            .wgpu_render_state
            .as_ref()
            .expect("CanScope requires the WGPU renderer")
            .target_format;
        Self {
            state,
            synthetic,
            session,
            chart_client,
            target_format,
            bench,
            startup_traces,
            startup_playback_pending,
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
        match self.session.poll_index_task() {
            Ok(true) => {
                if let Some(path) = self.startup_traces.pop_front() {
                    if let Some(cache_dir) = config::cache_dir() {
                        self.session.begin_add_asc(path, cache_dir);
                    } else {
                        tracing::error!("failed to resolve application cache directory");
                        self.startup_traces.clear();
                        self.startup_playback_pending = false;
                    }
                } else if self.startup_playback_pending {
                    let signals = self.session.dbc_signals(0);
                    if let Err(error) = self.session.select_signals(signals) {
                        tracing::error!(error = %error, "failed to register startup chart signals");
                    }
                    if let Err(error) = self.session.play() {
                        tracing::error!(error = %error, "failed to start startup playback");
                    }
                    self.startup_playback_pending = false;
                }
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!(error = %error, "startup ASC indexing failed");
                self.startup_traces.clear();
                self.startup_playback_pending = false;
            }
        }
        if matches!(
            self.session.snapshot().load,
            canscope_app_core::LoadState::Indexing { .. }
        ) {
            root.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if self.session.snapshot().playback.state == canscope_app_core::PlaybackStatus::Playing {
            if let Err(error) = self.session.tick(Instant::now()) {
                tracing::error!(error = %error, "session playback tick failed");
            }
            root.ctx().request_repaint();
        }
        let signals = self.synthetic.as_ref().map_or_else(
            || self.session.signals().to_vec(),
            |runtime| runtime.signals.clone(),
        );
        self.state.apply(Command::SetSessionSnapshot(Box::new(
            self.session.snapshot(),
        )));
        ensure_chart_signals(&mut self.state, &signals);
        self.chart_client.set_signals(signals.clone());
        let latest = self
            .synthetic
            .as_ref()
            .map(SyntheticRuntime::latest_timestamp)
            .or_else(|| self.session.latest_timestamp())
            .unwrap_or(0.0);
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
        ui::sidebar::render(root, &mut self.state, &signals);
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
    if !signals.is_empty()
        && state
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
    fn startup_files_routes_trace_and_dbc_paths() {
        let files = StartupFiles::from_args([
            OsString::from("canscope"),
            OsString::from("--bench"),
            OsString::from("trace.ASC"),
            OsString::from("signals.dbc"),
            OsString::from("notes.txt"),
        ]);
        assert_eq!(files.traces, vec![PathBuf::from("trace.ASC")]);
        assert_eq!(files.dbcs, vec![PathBuf::from("signals.dbc")]);
    }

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
