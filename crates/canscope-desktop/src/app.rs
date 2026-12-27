use canscope_app_core::{
    AppState, ChartSignalJson, ChartWindowState, Command, DbcCommand, Event, FilterConfigJson,
    PanelId, PanelKind, PlaybackCommand, ProjectConfig, RecentProjectEntry, UI_LAYOUT_VERSION,
    UiLayout,
};
use canscope_chartdata::SeriesKey;
use canscope_dbc::{Dbc, parse_dbc};
use eframe::{App, CreationContext, Frame};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Instant;
use std::{
    collections::{BTreeSet, HashSet, VecDeque},
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};
use wgpu::TextureFormat;

use crate::bench::{BenchConfig, BenchRun};
use crate::data::client::ChartDataClient;
use crate::data::session_runtime::{SessionRuntime, resolve_project_path};
use crate::data::synthetic::SyntheticRuntime;
use crate::logging::RuntimeLogFilter;
use crate::ui::chart_sidebar::SidebarState;
use crate::ui::frame_table::FrameTableState;
use crate::ui::playback::PlaybackPanelState;
use crate::ui::resource::ResourcePanelState;
use crate::ui::welcome::WelcomeAction;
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
    screen: Screen,
    state: AppState,
    synthetic: Option<SyntheticRuntime>,
    session: SessionRuntime,
    chart_client: ChartDataClient,
    target_format: TextureFormat,
    bench: Option<BenchRun>,
    startup_traces: VecDeque<PathBuf>,
    detached_frame_monitor: Option<PanelId>,
    frame_table_state: FrameTableState,
    playback_panel_state: PlaybackPanelState,
    resource_panel_state: ResourcePanelState,
    sidebar_state: SidebarState,
    ribbon_state: ui::ribbon::RibbonState,
    available_signal_groups: Vec<canscope_app_core::DbcSignalGroup>,
    available_dbc_network_messages: Vec<canscope_app_core::DbcNetworkMessage>,
    available_signals_revision: u64,
    dbc_error: Option<String>,
    egui_ctx: egui::Context,
    file_dialog_sender: Sender<TraceFileDialogMessage>,
    file_dialog_receiver: Receiver<TraceFileDialogMessage>,
    trace_load_feedback: TraceLoadFeedback,
    dbc_file_dialog_sender: Sender<Vec<PathBuf>>,
    dbc_file_dialog_receiver: Receiver<Vec<PathBuf>>,
    new_project_folder_dialog_sender: Sender<Option<PathBuf>>,
    new_project_folder_dialog_receiver: Receiver<Option<PathBuf>>,
    project_save_dialog_sender: Sender<Option<PathBuf>>,
    project_save_dialog_receiver: Receiver<Option<PathBuf>>,
    runtime_log_export_sender: Sender<Option<Result<PathBuf, String>>>,
    runtime_log_export_receiver: Receiver<Option<Result<PathBuf, String>>>,
    project_open_dialog_sender: Sender<Result<Option<LoadedProject>, String>>,
    project_open_dialog_receiver: Receiver<Result<Option<LoadedProject>, String>>,
    dbc_import_sender: Sender<(u64, Vec<(PathBuf, Result<Dbc, String>)>)>,
    dbc_import_receiver: Receiver<(u64, Vec<(PathBuf, Result<Dbc, String>)>)>,
    dbc_import_generation: u64,
    pending_dbc_imports: HashSet<(u64, PathBuf)>,
    ready_dbc_imports: VecDeque<(u64, PathBuf, Result<Dbc, String>)>,
    pending_project_switch: Option<PendingProjectSwitch>,
    pending_new_project_template: Option<ui::backstage::NewProjectTemplate>,
    new_project_dialog_state: ui::new_project::State,
    allow_dirty_close: bool,
    recent_projects: Vec<RecentProjectEntry>,
    project_open_stage: Option<ProjectOpenStage>,
    settings_draft: Option<canscope_app_core::AppSettings>,
    project_error: Option<String>,
    runtime_log_filter: RuntimeLogFilter,
    statusbar_state: ui::statusbar::State,
    frame_metrics: FrameMetrics,
    system_memory_updated_at: Instant,
    available_system_memory_bytes: Option<u64>,
    system_memory_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Welcome,
    ProjectLoading,
    Workspace,
    UiGallery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectOpenStage {
    Loading,
    Scanning,
}

fn project_open_scan_finished(
    stage: Option<ProjectOpenStage>,
    load: &canscope_app_core::LoadState,
) -> bool {
    stage == Some(ProjectOpenStage::Scanning)
        && !matches!(load, canscope_app_core::LoadState::Indexing { .. })
}

enum TraceFileDialogMessage {
    FilesSelected(Vec<PathBuf>),
    FolderScanStarted,
    FolderScanFinished(Result<Vec<PathBuf>, String>),
}

const TRACE_LOAD_FEEDBACK_DELAY: Duration = Duration::from_millis(225);
const FRAME_METRICS_LOG_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct FrameMetrics {
    frame_total: Duration,
    tick: Duration,
    ticks: u64,
    frames: u64,
    last_log: Option<Instant>,
}

impl FrameMetrics {
    fn record(&mut self, frame_total: Duration, tick: Duration, frames: usize) {
        self.frame_total += frame_total;
        self.tick += tick;
        self.ticks += 1;
        self.frames += frames as u64;

        let now = Instant::now();
        let Some(last_log) = self.last_log else {
            self.last_log = Some(now);
            return;
        };
        let elapsed = now.saturating_duration_since(last_log);
        if elapsed < FRAME_METRICS_LOG_INTERVAL {
            return;
        }

        let ticks = self.ticks.max(1);
        let render = self.frame_total.saturating_sub(self.tick);
        tracing::debug!(
            frame_total_us = format!(
                "{:.1}",
                self.frame_total.as_secs_f64() * 1_000_000.0 / ticks as f64
            ),
            tick_us = format!(
                "{:.1}",
                self.tick.as_secs_f64() * 1_000_000.0 / ticks as f64
            ),
            render_us = format!("{:.1}", render.as_secs_f64() * 1_000_000.0 / ticks as f64),
            ticks = format!("{:.1}", self.ticks as f64 / elapsed.as_secs_f64()),
            frames = format!("{:.0}", self.frames as f64 / elapsed.as_secs_f64()),
            "playback frame timing"
        );
        self.frame_total = Duration::ZERO;
        self.tick = Duration::ZERO;
        self.ticks = 0;
        self.frames = 0;
        self.last_log = Some(now);
    }
}

#[derive(Default)]
struct TraceLoadFeedback {
    started_at: Option<Instant>,
    scanning_folder: bool,
}

impl TraceLoadFeedback {
    fn begin(&mut self, now: Instant) {
        self.started_at.get_or_insert(now);
    }

    fn begin_folder_scan(&mut self, now: Instant) {
        self.begin(now);
        self.scanning_folder = true;
    }

    fn finish_folder_scan(&mut self) {
        self.scanning_folder = false;
    }

    fn is_active(&self) -> bool {
        self.started_at.is_some()
    }

    fn should_show_overlay(&self, now: Instant) -> bool {
        self.started_at.is_some_and(|started_at| {
            now.saturating_duration_since(started_at) >= TRACE_LOAD_FEEDBACK_DELAY
        })
    }

    fn sync(&mut self, indexing: bool) {
        if !self.scanning_folder && !indexing {
            self.started_at = None;
        }
    }
}

enum PendingProjectSwitch {
    New,
    Open(LoadedProject),
    StopAndNew,
    StopAndLoad(LoadedProject),
    StopAndOpen(LoadedProject),
    CloseProject,
    StopAndCloseProject,
    Close,
}

struct LoadedProject {
    path: PathBuf,
    project: ProjectConfig,
    parsed_dbcs: Vec<(PathBuf, Dbc)>,
}

fn sample_available_system_memory() -> (Option<u64>, Option<String>) {
    match canscope_chartdata::available_system_memory_bytes() {
        Ok(available) => (available, None),
        Err(error) => (None, Some(error)),
    }
}

#[derive(Clone, Copy)]
enum ProjectSwitchDecision {
    Save,
    Discard,
    Cancel,
}

impl CanScopeApp {
    fn open_dbc_file_dialog(&self) {
        let sender = self.dbc_file_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let paths = rfd::FileDialog::new()
                .add_filter("DBC files", &["dbc"])
                .pick_files()
                .unwrap_or_default();
            if sender.send(paths).is_err() {
                tracing::debug!("DBC file dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    pub fn new(
        cc: &CreationContext<'_>,
        bench_config: Option<BenchConfig>,
        startup_files: StartupFiles,
        runtime_log_filter: RuntimeLogFilter,
    ) -> Self {
        cc.egui_ctx.set_fonts(fonts::load_font_definitions());
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut state = AppState::default();
        if let Some(settings) = config::load_settings() {
            state.settings = settings;
        }
        theme::apply_theme(&cc.egui_ctx, state.settings.theme_preference);
        runtime_log_filter.update(&state.settings.log);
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
        let bench =
            bench_config.map(|config| BenchRun::new_with_extended(config, cc.egui_ctx.clone()));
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
        let has_startup_files = !startup_files.traces.is_empty() || !startup_files.dbcs.is_empty();
        let (recent_projects, initial_project_error) = match config::load_recent_projects() {
            Ok(projects) => (projects, None),
            Err(error) => {
                tracing::error!(error = %error, "failed to load recent projects");
                (Vec::new(), Some(format!("读取最近工程列表失败：{error}")))
            }
        };
        let restore_path = restore_project_path(
            state.settings.restore_last_project_on_startup,
            has_startup_files,
            bench.is_some(),
            &recent_projects,
        );
        let screen = if std::env::var_os("CANSCOPE_UI_GALLERY").is_some() {
            Screen::UiGallery
        } else {
            startup_screen(has_startup_files, bench.is_some())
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
        session.configure_cache(&state.settings.cache);
        let mut startup_traces: VecDeque<_> = startup_files.traces.into();
        let startup_dbc_paths = startup_files.dbcs;
        let dbc_error = None;
        if !startup_traces.is_empty() {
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
        let (file_dialog_sender, file_dialog_receiver) = std::sync::mpsc::channel();
        let (project_open_dialog_sender, project_open_dialog_receiver) = std::sync::mpsc::channel();
        let (dbc_file_dialog_sender, dbc_file_dialog_receiver) = std::sync::mpsc::channel();
        let (dbc_import_sender, dbc_import_receiver) = std::sync::mpsc::channel();
        let (new_project_folder_dialog_sender, new_project_folder_dialog_receiver) =
            std::sync::mpsc::channel();
        let (project_save_dialog_sender, project_save_dialog_receiver) = std::sync::mpsc::channel();
        let (runtime_log_export_sender, runtime_log_export_receiver) = std::sync::mpsc::channel();
        let available_signal_groups = collect_available_signal_groups(&session);
        let available_dbc_network_messages = session.dbc_network_messages();
        let available_signals_revision = session.dbc_revision();
        let (project_error, project_open_stage) = match (&restore_path, initial_project_error) {
            (Some(_), error) => (error, Some(ProjectOpenStage::Loading)),
            (None, error) => (error, None),
        };
        let (available_system_memory_bytes, system_memory_error) = sample_available_system_memory();
        if let Some(error) = &system_memory_error {
            tracing::warn!(error, "failed to query available system memory");
        }
        let mut app = Self {
            screen,
            state,
            synthetic,
            session,
            chart_client,
            target_format,
            bench,
            startup_traces,
            detached_frame_monitor: None,
            frame_table_state: FrameTableState::default(),
            playback_panel_state: PlaybackPanelState::default(),
            resource_panel_state: ResourcePanelState::default(),
            sidebar_state: SidebarState::default(),
            ribbon_state: ui::ribbon::RibbonState::default(),
            available_signal_groups,
            available_dbc_network_messages,
            available_signals_revision,
            dbc_error,
            egui_ctx: cc.egui_ctx.clone(),
            file_dialog_sender,
            file_dialog_receiver,
            trace_load_feedback: TraceLoadFeedback::default(),
            dbc_file_dialog_sender,
            dbc_file_dialog_receiver,
            new_project_folder_dialog_sender,
            new_project_folder_dialog_receiver,
            project_save_dialog_sender,
            project_save_dialog_receiver,
            runtime_log_export_sender,
            runtime_log_export_receiver,
            project_open_dialog_sender,
            project_open_dialog_receiver,
            dbc_import_sender,
            dbc_import_receiver,
            dbc_import_generation: 0,
            pending_dbc_imports: HashSet::new(),
            ready_dbc_imports: VecDeque::new(),
            pending_project_switch: None,
            pending_new_project_template: None,
            new_project_dialog_state: ui::new_project::State::default(),
            allow_dirty_close: false,
            recent_projects,
            project_open_stage,
            settings_draft: None,
            project_error,
            runtime_log_filter,
            statusbar_state: ui::statusbar::State::default(),
            frame_metrics: FrameMetrics::default(),
            system_memory_updated_at: Instant::now(),
            available_system_memory_bytes,
            system_memory_error,
        };
        app.begin_dbc_import(startup_dbc_paths);
        if let Some(path) = restore_path {
            app.open_project_path_async(path);
        }
        app
    }
}

impl App for CanScopeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut Frame) {
        self.poll_project_open_dialog_result();
        self.poll_project_open_progress(ctx);
    }

    fn ui(&mut self, root: &mut egui::Ui, frame: &mut Frame) {
        let frame_started = Instant::now();
        self.poll_file_dialog_results();
        self.poll_dbc_import_results();
        self.poll_dbc_file_dialog_results();
        self.poll_project_save_dialog_result();
        self.poll_runtime_log_export_result();
        self.poll_new_project_folder_dialog_result();
        if let Some(bench) = &self.bench
            && bench.complete()
        {
            if let Some(report) = self.bench.as_mut().and_then(BenchRun::take_report) {
                println!("{report}");
            }
            root.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.screen != Screen::Workspace {
            self.close_detached_frame_monitor(&root.ctx());
        }
        if self.screen == Screen::Workspace {
            if self.system_memory_updated_at.elapsed() >= Duration::from_secs(1) {
                let (available, error) = sample_available_system_memory();
                if let Some(error) = &error
                    && self.system_memory_error.as_ref() != Some(error)
                {
                    tracing::warn!(error, "failed to query available system memory");
                }
                self.available_system_memory_bytes = available;
                self.system_memory_error = error;
                self.system_memory_updated_at = Instant::now();
                if let Err(error) = self.session.poll_memory_pressure(Instant::now()) {
                    tracing::error!(error = %error, "memory pressure polling failed");
                }
            }
            root.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let load = self.session.snapshot().load;
        let is_indexing = matches!(&load, canscope_app_core::LoadState::Indexing { .. });
        self.trace_load_feedback.sync(is_indexing);
        if let Some(started_at) = self.trace_load_feedback.started_at {
            let elapsed = Instant::now().saturating_duration_since(started_at);
            if elapsed < TRACE_LOAD_FEEDBACK_DELAY {
                root.ctx()
                    .request_repaint_after(TRACE_LOAD_FEEDBACK_DELAY - elapsed);
            }
        }
        let mut tick_duration = Duration::ZERO;
        let mut tick_frames = 0;
        let mut tick_called = false;
        if self.session.snapshot().playback.state == canscope_app_core::PlaybackStatus::Playing {
            tick_called = true;
            let tick_started = Instant::now();
            match self.session.tick(tick_started) {
                Ok(tick) => tick_frames = tick.frames.len(),
                Err(error) => {
                    tracing::error!(error = %error, "session playback tick failed");
                }
            }
            tick_duration = tick_started.elapsed();
            root.ctx().request_repaint();
        }
        let signals = self.synthetic.as_ref().map_or_else(
            || self.session.signals().to_vec(),
            |runtime| runtime.signals.clone(),
        );
        self.state.apply(Command::SetSessionSnapshot(Box::new(
            self.session.snapshot(),
        )));
        let close_approved = self.allow_dirty_close;
        let close_requested = root.ctx().input(|input| input.viewport().close_requested());
        if close_approved && close_requested {
            self.allow_dirty_close = false;
        }
        let close_cancelled = handle_close_request(
            &root.ctx(),
            close_requested,
            self.state.session.project.dirty,
            close_approved,
            || persist_ui_layout(&self.state),
        );
        if close_cancelled {
            self.pending_project_switch = Some(PendingProjectSwitch::Close);
        } else if close_requested {
            self.close_detached_frame_monitor(&root.ctx());
        }
        if self.state.session.project.dirty
            && self.state.session.project.config != *self.session.project_config()
        {
            self.session
                .update_project_editor_fields(&self.state.session.project.config);
        }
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
        let mut events = Vec::new();
        if self.trace_load_feedback.is_active() {
            let load = self.session.snapshot().load.clone();
            ui::components::render_trace_loading_overlay(
                &root.ctx(),
                self.trace_load_feedback.should_show_overlay(Instant::now()),
                &load,
            );
        }
        if self.screen == Screen::UiGallery {
            egui::CentralPanel::default().show(root, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui::components::render_gallery(ui);
                });
            });
        } else if self.screen == Screen::Welcome {
            let actions = ui::welcome::render(
                root,
                &self.recent_projects,
                &mut self.state.settings.restore_last_project_on_startup,
                self.project_error.as_deref(),
            );
            self.dispatch_welcome_actions(actions);
        } else if self.screen == Screen::ProjectLoading {
            let _ = ui::welcome::render(
                root,
                &self.recent_projects,
                &mut self.state.settings.restore_last_project_on_startup,
                self.project_error.as_deref(),
            );
            let message = self.project_open_message();
            ui::project_loading::render(&root.ctx().clone(), &message);
        } else {
            events.extend(ui::ribbon::render_with_state(
                root,
                &mut self.state,
                &mut self.ribbon_state,
                &mut self.resource_panel_state,
                self.screen == Screen::Workspace,
            ));
            if self.available_signals_revision != self.session.dbc_revision() {
                self.available_signal_groups = collect_available_signal_groups(&self.session);
                self.available_dbc_network_messages = self.session.dbc_network_messages();
                self.available_signals_revision = self.session.dbc_revision();
            }
            let cache_usage_bytes = self.session.cache_used_bytes();
            let source_loaded = !self.session.playlist_entries().is_empty();
            events.extend(ui::statusbar::render(
                root,
                &mut self.statusbar_state,
                self.session.snapshot().playback.state,
                source_loaded,
                self.state.work_mode,
                cache_usage_bytes,
                self.session.cache_limit_bytes(),
                self.available_system_memory_bytes,
            ));
            events.extend(ui::workspace::render(
                root,
                &mut self.state,
                &mut self.detached_frame_monitor,
                &mut self.chart_client,
                &self.session,
                &mut self.frame_table_state,
                &mut self.playback_panel_state,
                &mut self.resource_panel_state,
                &mut self.sidebar_state,
                &signals,
                &self.available_signal_groups,
                &self.available_dbc_network_messages,
                self.dbc_error.as_deref(),
                latest,
                self.target_format,
            ));
            if self.statusbar_state.log_panel.open {
                let palette = theme::palette(root.ctx());
                let workspace = self.state.workspace;
                let workspace_rect = egui::Rect::from_min_size(
                    egui::pos2(workspace.x, workspace.y),
                    egui::vec2(workspace.width, workspace.height),
                );
                if ui::log_panel::render(
                    root,
                    &mut self.statusbar_state.log_panel,
                    &self.runtime_log_filter,
                    &palette,
                    workspace_rect,
                ) {
                    events.push(Event::ExportRuntimeLogsRequested);
                }
            }
            let backstage_actions = ui::backstage::render(
                &root.ctx(),
                &mut self.ribbon_state.backstage,
                self.screen == Screen::Workspace,
                &self.recent_projects,
            );
            self.dispatch_backstage_actions(backstage_actions);
        }
        if let Some(action) = ui::settings::render(root, &mut self.settings_draft) {
            match action {
                ui::settings::SettingsAction::Apply(settings) => {
                    self.apply_settings(settings);
                }
                ui::settings::SettingsAction::Cancel => self.settings_draft = None,
            }
        }
        if let Some(action) = ui::new_project::render(
            &root.ctx(),
            &mut self.new_project_dialog_state,
            self.pending_new_project_template,
        ) {
            match action {
                ui::new_project::Action::Browse => self.open_new_project_folder_dialog(),
                ui::new_project::Action::Create(path) if path.exists() => {
                    self.new_project_dialog_state.error =
                        Some("目标工程文件已存在，请更换工程名称或位置。".to_owned());
                }
                ui::new_project::Action::Create(path) => {
                    self.new_project_dialog_state.open = false;
                    self.create_new_project(path);
                }
                ui::new_project::Action::Cancel => {
                    self.new_project_dialog_state.open = false;
                    self.pending_new_project_template = None;
                }
            }
        }
        if self.screen != Screen::Welcome
            && let Some(error) = &self.project_error
        {
            let mut close = false;
            egui::Window::new("工程操作失败")
                .collapsible(false)
                .resizable(false)
                .show(root.ctx(), |ui| {
                    ui.label(error);
                    close = ui.button("关闭").clicked();
                });
            if close {
                self.project_error = None;
            }
        }
        if matches!(
            self.pending_project_switch,
            Some(
                PendingProjectSwitch::StopAndNew
                    | PendingProjectSwitch::StopAndLoad(_)
                    | PendingProjectSwitch::StopAndOpen(_)
                    | PendingProjectSwitch::StopAndCloseProject
            )
        ) {
            let mut decision = None;
            egui::Window::new("回放正在进行")
                .collapsible(false)
                .resizable(false)
                .show(root.ctx(), |ui| {
                    ui.label("切换工程前需要停止当前回放。是否停止并继续？");
                    ui.horizontal(|ui| {
                        if ui.button("停止并继续").clicked() {
                            decision = Some(true);
                        }
                        if ui.button("取消").clicked() {
                            decision = Some(false);
                        }
                    });
                });
            match decision {
                Some(true) => match self.pending_project_switch.take() {
                    Some(PendingProjectSwitch::StopAndOpen(project)) => {
                        self.session.stop();
                        self.request_project_open(project);
                    }
                    Some(PendingProjectSwitch::StopAndLoad(project)) => {
                        self.session.stop();
                        self.load_project(project);
                    }
                    Some(PendingProjectSwitch::StopAndNew) => {
                        self.session.stop();
                        self.request_new_project();
                    }
                    Some(PendingProjectSwitch::StopAndCloseProject) => {
                        self.session.stop();
                        self.request_close_project();
                    }
                    _ => {}
                },
                Some(false) => {
                    self.pending_project_switch = None;
                    self.pending_new_project_template = None;
                }
                None => {}
            }
        } else {
            let decision = if matches!(
                self.pending_project_switch,
                Some(PendingProjectSwitch::Close)
            ) {
                show_unsaved_close_dialog(root.ctx(), &self.state.session.project.config.name)
            } else if let Some(action) =
                self.pending_project_switch
                    .as_ref()
                    .map(|pending| match pending {
                        PendingProjectSwitch::New => "新建",
                        PendingProjectSwitch::Open(_) => "打开",
                        PendingProjectSwitch::StopAndNew => "新建",
                        PendingProjectSwitch::StopAndLoad(_) => "新建",
                        PendingProjectSwitch::StopAndOpen(_) => "打开",
                        PendingProjectSwitch::CloseProject
                        | PendingProjectSwitch::StopAndCloseProject => "关闭",
                        PendingProjectSwitch::Close => "关闭",
                    })
            {
                let mut decision = None;
                egui::Window::new("未保存的工程")
                    .collapsible(false)
                    .resizable(false)
                    .show(root.ctx(), |ui| {
                        ui.label(format!("当前工程有未保存的更改。是否先保存再{action}？"));
                        ui.horizontal(|ui| {
                            if ui.button(format!("保存并{action}")).clicked() {
                                decision = Some(ProjectSwitchDecision::Save);
                            }
                            if ui.button(format!("放弃并{action}")).clicked() {
                                decision = Some(ProjectSwitchDecision::Discard);
                            }
                            if ui.button("取消").clicked() {
                                decision = Some(ProjectSwitchDecision::Cancel);
                            }
                        });
                    });
                decision
            } else {
                None
            };
            match decision {
                Some(ProjectSwitchDecision::Save) if self.state.session.project.dirty => {
                    self.save_project(false)
                }
                Some(ProjectSwitchDecision::Save) => self.apply_pending_project_switch(),
                Some(ProjectSwitchDecision::Discard)
                    if matches!(
                        self.pending_project_switch,
                        Some(PendingProjectSwitch::Close)
                    ) =>
                {
                    self.allow_dirty_close = true;
                    self.apply_pending_project_switch();
                }
                Some(ProjectSwitchDecision::Discard) => self.apply_pending_project_switch(),
                Some(ProjectSwitchDecision::Cancel) => {
                    self.pending_project_switch = None;
                    self.pending_new_project_template = None;
                }
                None => {}
            }
        }
        if self.frame_table_state.clear_requested && !self.trace_load_feedback.is_active() {
            self.session.clear_frame_log();
            self.frame_table_state.clear_requested = false;
        }
        if self.trace_load_feedback.is_active() {
            events.clear();
        }
        self.dispatch_events(events);
        if let Some(bench) = &mut self.bench {
            bench.record_frame(frame_started.elapsed());
            root.ctx().request_repaint();
        }
        if tick_called {
            self.frame_metrics
                .record(frame_started.elapsed(), tick_duration, tick_frames);
        }
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        if self.bench.is_some() {
            return;
        }
        persist_ui_layout(&self.state);
        if let Err(error) = config::save_settings(&self.state.settings) {
            tracing::warn!(error = %error, "failed to save application settings");
        }
    }
}

fn persist_ui_layout(state: &AppState) {
    let layout = UiLayout {
        version: UI_LAYOUT_VERSION,
        panels: state.panels.clone(),
        sidebar: state.ui.clone(),
        chart: state.chart.clone(),
    };
    if !config::save_layout(&layout) {
        tracing::warn!("failed to save UI layout");
    }
}

impl CanScopeApp {
    fn project_open_message(&self) -> String {
        match self.project_open_stage.unwrap_or(ProjectOpenStage::Loading) {
            ProjectOpenStage::Loading => "正在加载工程并恢复界面布局…".to_owned(),
            ProjectOpenStage::Scanning => match self.session.snapshot().load {
                canscope_app_core::LoadState::Indexing {
                    current_file,
                    current_index,
                    total_files,
                    indexed_frames,
                } => format!(
                    "正在预扫描回放文件（{current_index}/{total_files}）：{current_file}，已索引 {indexed_frames} 帧"
                ),
                _ => "正在完成回放文件预扫描…".to_owned(),
            },
        }
    }

    fn open_project_file_dialog(&mut self) {
        if self.screen == Screen::Welcome {
            self.project_open_stage = Some(ProjectOpenStage::Loading);
            self.screen = Screen::ProjectLoading;
        }
        let sender = self.project_open_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .add_filter("CanScope project", &["canscope"])
                .pick_file()
                .map(load_project_bundle)
                .transpose();
            if sender.send(result).is_err() {
                tracing::debug!("project open dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn open_runtime_log_export_dialog(&self) {
        let sender = self.runtime_log_export_sender.clone();
        let ctx = self.egui_ctx.clone();
        let csv = self.runtime_log_filter.export_csv();
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .add_filter("CSV 文件", &["csv"])
                .set_file_name("canscope-runtime-logs.csv")
                .save_file()
                .map(|path| {
                    std::fs::write(&path, csv)
                        .map(|()| path.clone())
                        .map_err(|error| format!("{}: {error}", path.display()))
                });
            if sender.send(result).is_err() {
                tracing::debug!("runtime log export result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn poll_runtime_log_export_result(&mut self) {
        loop {
            match self.runtime_log_export_receiver.try_recv() {
                Ok(Some(Ok(path))) => {
                    tracing::info!(path = %path.display(), "runtime logs exported");
                    ui::components::toast(
                        &self.egui_ctx,
                        egui::Id::unique(egui::IdSalt::new("runtime-log-export-toast")),
                        ui::components::ToastKind::Success,
                        &format!("日志已导出：{}", path.display()),
                    );
                }
                Ok(Some(Err(error))) => {
                    tracing::error!(error, "failed to export runtime logs");
                    ui::components::toast(
                        &self.egui_ctx,
                        egui::Id::unique(egui::IdSalt::new("runtime-log-export-toast")),
                        ui::components::ToastKind::Error,
                        &format!("日志导出失败：{error}"),
                    );
                }
                Ok(None) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("runtime log export result channel disconnected");
                    break;
                }
            }
        }
    }

    fn poll_project_open_dialog_result(&mut self) {
        loop {
            match self.project_open_dialog_receiver.try_recv() {
                Ok(Ok(Some(project))) => {
                    self.project_open_stage = None;
                    self.request_project_open(project);
                }
                Ok(Ok(None)) => {
                    self.project_open_stage = None;
                    if self.screen == Screen::ProjectLoading {
                        self.screen = Screen::Welcome;
                    }
                }
                Ok(Err(error)) => {
                    self.project_open_stage = None;
                    if self.screen == Screen::ProjectLoading {
                        self.screen = Screen::Welcome;
                    }
                    self.show_project_error(error);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("project open dialog channel disconnected");
                    break;
                }
            }
        }
    }

    fn poll_project_open_progress(&mut self, ctx: &egui::Context) {
        match self.session.poll_index_task() {
            Ok(true) => {
                if let Some(path) = self.startup_traces.pop_front() {
                    if let Some(cache_dir) = config::cache_dir() {
                        self.session.begin_add_asc(path, cache_dir);
                    } else {
                        tracing::error!("failed to resolve application cache directory");
                        self.startup_traces.clear();
                    }
                }
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!(error = %error, "ASC indexing failed");
                if self.project_open_stage == Some(ProjectOpenStage::Scanning) {
                    self.project_error = Some(format!("工程回放文件预扫描失败：{error}"));
                }
                self.startup_traces.clear();
            }
        }

        let load = self.session.snapshot().load;
        if project_open_scan_finished(self.project_open_stage, &load) {
            self.project_open_stage = None;
            self.screen = Screen::Workspace;
            ctx.request_repaint();
        }
        if matches!(load, canscope_app_core::LoadState::Indexing { .. }) {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn open_project_path_async(&mut self, path: PathBuf) {
        if self.screen == Screen::Welcome {
            self.project_open_stage = Some(ProjectOpenStage::Loading);
            self.screen = Screen::ProjectLoading;
        }
        let sender = self.project_open_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = load_project_bundle(path).map(Some);
            if sender.send(result).is_err() {
                tracing::debug!("project path load receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn request_project_open(&mut self, project: LoadedProject) {
        match project_open_gate(
            self.session.snapshot().playback.state == canscope_app_core::PlaybackStatus::Playing,
            self.state.session.project.dirty,
        ) {
            ProjectOpenGate::ConfirmStop => {
                self.pending_project_switch = Some(PendingProjectSwitch::StopAndOpen(project));
            }
            ProjectOpenGate::ConfirmUnsaved => {
                self.pending_project_switch = Some(PendingProjectSwitch::Open(project));
            }
            ProjectOpenGate::Load => self.load_project(project),
        }
    }

    fn request_new_project(&mut self) {
        if self.session.snapshot().playback.state == canscope_app_core::PlaybackStatus::Playing {
            self.pending_project_switch = Some(PendingProjectSwitch::StopAndNew);
        } else if self.state.session.project.dirty {
            self.pending_project_switch = Some(PendingProjectSwitch::New);
        } else {
            self.open_new_project_dialog();
        }
    }

    fn open_new_project_dialog(&mut self) {
        self.pending_new_project_template.get_or_insert_default();
        self.new_project_dialog_state
            .begin(default_documents_directory());
    }

    fn request_close_project(&mut self) {
        if self.session.snapshot().playback.state == canscope_app_core::PlaybackStatus::Playing {
            self.pending_project_switch = Some(PendingProjectSwitch::StopAndCloseProject);
        } else if self.state.session.project.dirty {
            self.pending_project_switch = Some(PendingProjectSwitch::CloseProject);
        } else {
            self.close_project();
        }
    }

    fn close_project(&mut self) {
        let settings = self.state.settings.clone();
        self.session.stop();
        self.session = SessionRuntime::default();
        self.session.configure_cache(&settings.cache);
        self.chart_client = ChartDataClient::new(
            Arc::clone(&self.session.store),
            Vec::new(),
            self.bench.as_ref().map(|run| Arc::clone(&run.metrics)),
        );
        self.state = AppState::default();
        self.state.settings = settings;
        self.screen = Screen::Welcome;
        self.project_open_stage = None;
        self.frame_table_state = FrameTableState::default();
        self.playback_panel_state = PlaybackPanelState::default();
        self.resource_panel_state = ResourcePanelState::default();
        self.sidebar_state = SidebarState::default();
        self.ribbon_state = ui::ribbon::RibbonState::default();
        self.statusbar_state = ui::statusbar::State::default();
        self.available_signal_groups.clear();
        self.available_dbc_network_messages.clear();
        self.available_signals_revision = self.session.dbc_revision();
        self.project_error = None;
    }

    fn apply_pending_project_switch(&mut self) {
        match self.pending_project_switch.take() {
            Some(PendingProjectSwitch::New) => self.open_new_project_dialog(),
            Some(PendingProjectSwitch::Open(project)) => {
                if self.session.snapshot().playback.state
                    == canscope_app_core::PlaybackStatus::Playing
                {
                    self.pending_project_switch = Some(PendingProjectSwitch::StopAndOpen(project));
                } else {
                    self.load_project(project);
                }
            }
            Some(PendingProjectSwitch::StopAndNew) => {
                self.pending_project_switch = Some(PendingProjectSwitch::StopAndNew);
            }
            Some(PendingProjectSwitch::StopAndLoad(project)) => {
                self.pending_project_switch = Some(PendingProjectSwitch::StopAndLoad(project));
            }
            Some(PendingProjectSwitch::StopAndOpen(project)) => {
                self.pending_project_switch = Some(PendingProjectSwitch::StopAndOpen(project));
            }
            Some(PendingProjectSwitch::CloseProject) => self.close_project(),
            Some(PendingProjectSwitch::StopAndCloseProject) => {
                self.pending_project_switch = Some(PendingProjectSwitch::StopAndCloseProject);
            }
            Some(PendingProjectSwitch::Close) => {
                let ctx = self.egui_ctx.clone();
                self.close_detached_frame_monitor(&ctx);
                self.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    fn close_detached_frame_monitor(&mut self, ctx: &egui::Context) {
        if let Some(panel_id) = self.detached_frame_monitor.take() {
            ctx.send_viewport_cmd_to(
                crate::workspace::frame_monitor_viewport_id(panel_id),
                egui::ViewportCommand::Close,
            );
        }
    }

    fn open_new_project_folder_dialog(&self) {
        let sender = self.new_project_folder_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        let parent_folder = PathBuf::from(self.new_project_dialog_state.parent_folder.trim());
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("选择父文件夹");
            if parent_folder.is_dir() {
                dialog = dialog.set_directory(parent_folder);
            }
            let path = dialog.pick_folder();
            if sender.send(path).is_err() {
                tracing::debug!("new project folder dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn poll_new_project_folder_dialog_result(&mut self) {
        loop {
            match self.new_project_folder_dialog_receiver.try_recv() {
                Ok(Some(path)) => {
                    self.new_project_dialog_state.parent_folder = path.display().to_string();
                }
                Ok(None) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("new project folder dialog channel disconnected");
                    break;
                }
            }
        }
    }

    fn create_new_project(&mut self, path: PathBuf) {
        let path = with_project_extension(path);
        let mut project = empty_project_for_path(&path);
        project.chart_view = Some(self.state.settings.chart.clone());
        match config::save_project(&path, &project) {
            Ok(()) => {
                if let Some(template) = self.pending_new_project_template.take() {
                    apply_new_project_template(&mut self.state, template);
                }
                let loaded = LoadedProject {
                    path,
                    project,
                    parsed_dbcs: Vec::new(),
                };
                if self.session.snapshot().playback.state
                    == canscope_app_core::PlaybackStatus::Playing
                {
                    self.pending_project_switch = Some(PendingProjectSwitch::StopAndLoad(loaded));
                } else {
                    self.load_project(loaded);
                }
            }
            Err(error) => self.show_project_error(error.to_string()),
        }
    }

    fn load_project(&mut self, loaded: LoadedProject) {
        let Some(cache_dir) = config::cache_dir() else {
            if self.screen == Screen::ProjectLoading {
                self.screen = Screen::Welcome;
                self.project_open_stage = None;
            }
            self.show_project_error("无法获取缓存目录".into());
            return;
        };
        let LoadedProject {
            path,
            project,
            parsed_dbcs,
        } = loaded;
        if let Err(error) = self
            .session
            .load_project(project, &path, cache_dir, parsed_dbcs)
        {
            self.project_open_stage = None;
            if self.screen == Screen::ProjectLoading {
                self.screen = Screen::Welcome;
            }
            self.show_project_error(error.to_string());
            return;
        }

        self.dbc_import_generation = self.dbc_import_generation.saturating_add(1);
        self.pending_dbc_imports.clear();
        self.ready_dbc_imports.clear();
        self.frame_table_state = FrameTableState::default();
        let snapshot = self.session.snapshot();
        let is_indexing = matches!(
            &snapshot.load,
            canscope_app_core::LoadState::Indexing { .. }
        );
        self.project_open_stage = is_indexing.then_some(ProjectOpenStage::Scanning);
        self.screen = if is_indexing {
            Screen::ProjectLoading
        } else {
            Screen::Workspace
        };
        self.frame_table_state.filter = snapshot.filter.clone();
        self.state.session.project.dirty = false;
        self.state
            .apply(Command::SetSessionSnapshot(Box::new(snapshot)));
        self.state.apply(Command::SetFrameFilter(
            self.frame_table_state.filter.clone(),
        ));

        if self.state.chart.is_some() {
            self.state.chart = Some(ChartWindowState::default());
        }
        let chart_view_defaults = self
            .state
            .session
            .project
            .config
            .chart_view
            .clone()
            .unwrap_or_else(|| self.state.settings.chart.clone());
        let signals = self.session.signals().to_vec();
        if !signals.is_empty()
            && !self
                .state
                .panels
                .iter()
                .any(|panel| panel.kind == PanelKind::Chart)
        {
            self.state.apply(Command::OpenPanel(PanelKind::Chart));
        }
        if self.state.chart.is_some() {
            self.state.apply(Command::SetChartSignals(signals.clone()));
            if let Some(chart) = &mut self.state.chart {
                chart_view_defaults.apply_to_state(&mut chart.view);
            }
            let saved_signals = self.state.session.project.config.chart_signals.clone();
            for saved in &saved_signals {
                if !saved.visible
                    && signals.iter().any(|signal| {
                        signal.key.bus_id == saved.bus_id
                            && signal.key.can_id == saved.can_id
                            && signal.key.is_extended == saved.is_extended
                            && signal.key.signal_name.as_ref() == saved.signal_name
                    })
                {
                    let key = SeriesKey {
                        bus_id: saved.bus_id,
                        can_id: saved.can_id,
                        is_extended: saved.is_extended,
                        signal_name: saved.signal_name.clone().into_boxed_str(),
                    };
                    self.state.apply(Command::ToggleSignalVisible(key));
                }
            }
        }
        self.chart_client.set_signals(signals);
        self.available_signal_groups = collect_available_signal_groups(&self.session);
        self.available_dbc_network_messages = self.session.dbc_network_messages();
        self.available_signals_revision = self.session.dbc_revision();
        self.project_error = None;
        match config::record_recent_project(&path, &self.state.session.project.config.name) {
            Ok(projects) => self.recent_projects = projects,
            Err(error) => {
                self.show_project_error(format!("工程已打开，但更新最近工程列表失败：{error}"));
            }
        }
    }

    fn dispatch_backstage_actions(&mut self, actions: Vec<ui::backstage::BackstageAction>) {
        for action in actions {
            match action {
                ui::backstage::BackstageAction::Close => {}
                ui::backstage::BackstageAction::NewProject(template) => {
                    self.ribbon_state.backstage.open = false;
                    self.pending_new_project_template = Some(template);
                    self.request_new_project();
                }
                ui::backstage::BackstageAction::OpenProject => {
                    self.ribbon_state.backstage.open = false;
                    self.open_project_file_dialog();
                }
                ui::backstage::BackstageAction::OpenRecent(path) => {
                    self.ribbon_state.backstage.open = false;
                    self.open_project_path_async(path);
                }
                ui::backstage::BackstageAction::RemoveRecent(path) => {
                    match config::remove_recent_project(&path) {
                        Ok(projects) => self.recent_projects = projects,
                        Err(error) => self.show_project_error(format!(
                            "无法从最近工程中移除 {}：{error}",
                            path.display()
                        )),
                    }
                }
                ui::backstage::BackstageAction::ClearRecent => {
                    match config::clear_recent_projects() {
                        Ok(()) => self.recent_projects.clear(),
                        Err(error) => {
                            self.show_project_error(format!("无法清空最近工程列表：{error}"))
                        }
                    }
                }
                ui::backstage::BackstageAction::SaveProject => {
                    self.ribbon_state.backstage.open = false;
                    self.save_project(false);
                }
                ui::backstage::BackstageAction::SaveProjectAs => {
                    self.ribbon_state.backstage.open = false;
                    self.save_project(true);
                }
                ui::backstage::BackstageAction::CloseProject => {
                    self.ribbon_state.backstage.open = false;
                    self.request_close_project();
                }
            }
        }
    }

    fn dispatch_welcome_actions(&mut self, actions: Vec<WelcomeAction>) {
        for action in actions {
            match action {
                WelcomeAction::NewProject => self.request_new_project(),
                WelcomeAction::OpenProject => self.open_project_file_dialog(),
                WelcomeAction::OpenSettings => self.open_settings(),
                WelcomeAction::OpenRecent(path) => self.open_project_path_async(path),
                WelcomeAction::RemoveRecent(path) => match config::remove_recent_project(&path) {
                    Ok(projects) => self.recent_projects = projects,
                    Err(error) => self.show_project_error(format!(
                        "无法从最近工程中移除 {}：{error}",
                        path.display()
                    )),
                },
                WelcomeAction::RestoreLastProjectOnStartupChanged(enabled) => {
                    self.state.settings.restore_last_project_on_startup = enabled;
                    match config::save_settings(&self.state.settings) {
                        Ok(()) => {}
                        Err(error) => {
                            self.show_project_error(format!("保存启动设置失败：{error}"));
                        }
                    }
                }
                WelcomeAction::DismissError => self.project_error = None,
            }
        }
    }

    fn open_settings(&mut self) {
        self.settings_draft = Some(self.state.settings.clone());
    }

    fn apply_settings(&mut self, mut settings: canscope_app_core::AppSettings) {
        settings.normalize();
        match config::save_settings(&settings) {
            Ok(()) => {
                self.session.configure_cache(&settings.cache);
                let cache_policy_error = self.session.enforce_cache_budget().err();
                self.runtime_log_filter.update(&settings.log);
                theme::apply_theme(&self.egui_ctx, settings.theme_preference);
                self.state.settings = settings;
                self.settings_draft = None;
                if let Some(error) = cache_policy_error {
                    self.show_project_error(format!("应用缓存预算策略失败：{error}"));
                }
            }
            Err(error) => {
                self.show_project_error(format!("保存设置失败：{error}"));
            }
        }
    }

    fn show_project_error(&mut self, error: String) {
        tracing::error!(error = %error, "project operation failed");
        self.project_error = Some(error);
    }

    fn open_project_save_dialog(&self) {
        let sender = self.project_save_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        let project_name = self.state.session.project.config.name.clone();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .add_filter("CanScope project", &["canscope"])
                .set_file_name(format!("{project_name}.canscope"))
                .save_file();
            if sender.send(path).is_err() {
                tracing::debug!("project save dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn poll_project_save_dialog_result(&mut self) {
        loop {
            match self.project_save_dialog_receiver.try_recv() {
                Ok(Some(path)) => self.save_project_to(path),
                Ok(None) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("project save dialog channel disconnected");
                    break;
                }
            }
        }
    }

    fn save_project(&mut self, save_as: bool) {
        if !save_as && let Some(path) = self.state.session.project.path.clone() {
            self.save_project_to(path);
        } else {
            self.open_project_save_dialog();
        }
    }

    fn save_project_to(&mut self, path: PathBuf) {
        let path = with_project_extension(path);
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名工程".into());
        let now = config::current_timestamp();
        let mut project = self.state.session.project.config.clone();
        project.merge_runtime_owned_fields_from(self.session.project_config());
        project.name = name;
        if project.created_at.is_empty() {
            project.created_at.clone_from(&now);
        }
        project.modified_at = now;
        project.last_position = self
            .session
            .snapshot()
            .playback
            .current_time
            .unwrap_or_default();
        project.filters = FilterConfigJson {
            can_id: self.frame_table_state.filter.can_id.clone(),
            time_start: self
                .frame_table_state
                .filter
                .time_start
                .map_or_else(String::new, |time| time.to_string()),
            time_end: self
                .frame_table_state
                .filter
                .time_end
                .map_or_else(String::new, |time| time.to_string()),
        };
        project.chart_signals = self.state.chart.as_ref().map_or_else(Vec::new, |chart| {
            chart
                .signals
                .iter()
                .map(|signal| ChartSignalJson {
                    bus_id: signal.key.bus_id,
                    can_id: signal.key.can_id,
                    is_extended: signal.key.is_extended,
                    signal_name: signal.key.signal_name.to_string(),
                    unit: signal.unit.clone(),
                    visible: chart.visible.contains(&signal.key),
                    ..ChartSignalJson::default()
                })
                .collect()
        });
        let mut chart_view = project
            .chart_view
            .clone()
            .unwrap_or_else(|| self.state.settings.chart.clone());
        if let Some(chart) = &self.state.chart {
            chart_view.update_from_state(&chart.view);
        }
        project.chart_view = Some(chart_view);

        match config::save_project(&path, &project) {
            Ok(()) => {
                let recent_result = config::record_recent_project(&path, &project.name);
                self.session.mark_project_saved(path.clone(), project);
                apply_saved_project_snapshot(&mut self.state, self.session.snapshot());
                self.project_error = match recent_result {
                    Ok(projects) => {
                        self.recent_projects = projects;
                        None
                    }
                    Err(error) => {
                        tracing::error!(error = %error, "failed to update recent projects");
                        Some(format!("工程已保存，但更新最近工程列表失败：{error}"))
                    }
                };
                if self.pending_project_switch.is_some() {
                    self.apply_pending_project_switch();
                }
            }
            Err(error) => {
                tracing::error!(error = %error, "failed to save project");
                self.project_error = Some(error.to_string());
            }
        }
    }

    fn open_trace_file_dialog(&self) {
        let sender = self.file_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let paths = rfd::FileDialog::new()
                .add_filter("CAN traces", &["asc", "csv"])
                .pick_files()
                .unwrap_or_default();
            if sender
                .send(TraceFileDialogMessage::FilesSelected(paths))
                .is_err()
            {
                tracing::debug!("file dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn open_trace_folder_dialog(&self) {
        let sender = self.file_dialog_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let Some(folder) = rfd::FileDialog::new().pick_folder() else {
                ctx.request_repaint();
                return;
            };
            if sender
                .send(TraceFileDialogMessage::FolderScanStarted)
                .is_err()
            {
                tracing::debug!("folder dialog result receiver closed");
                return;
            }
            ctx.request_repaint();
            let result = collect_trace_files(folder);
            if sender
                .send(TraceFileDialogMessage::FolderScanFinished(result))
                .is_err()
            {
                tracing::debug!("folder dialog result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn poll_file_dialog_results(&mut self) {
        loop {
            match self.file_dialog_receiver.try_recv() {
                Ok(TraceFileDialogMessage::FilesSelected(paths)) => {
                    self.begin_add_trace_files(paths);
                }
                Ok(TraceFileDialogMessage::FolderScanStarted) => {
                    self.trace_load_feedback.begin_folder_scan(Instant::now());
                }
                Ok(TraceFileDialogMessage::FolderScanFinished(result)) => {
                    self.trace_load_feedback.finish_folder_scan();
                    match result {
                        Ok(paths) => self.begin_add_trace_files(paths),
                        Err(error) => {
                            tracing::error!(error = %error, "failed to scan selected folder")
                        }
                    }
                    self.sync_trace_load_feedback();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("file dialog result channel disconnected");
                    break;
                }
            }
        }
    }

    fn begin_add_trace_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.trace_load_feedback.begin(Instant::now());
        let Some(cache_dir) = config::cache_dir() else {
            tracing::error!("failed to resolve application cache directory");
            self.sync_trace_load_feedback();
            return;
        };
        self.session.begin_add_ascs(paths, cache_dir);
        self.egui_ctx.request_repaint();
    }

    fn sync_trace_load_feedback(&mut self) {
        let indexing = matches!(
            self.session.snapshot().load,
            canscope_app_core::LoadState::Indexing { .. }
        );
        self.trace_load_feedback.sync(indexing);
    }

    fn begin_dbc_import(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let generation = self.dbc_import_generation;
        let loaded_paths = self
            .session
            .dbc_resources()
            .into_iter()
            .map(|resource| canonical_or_original(&resource.path))
            .collect::<BTreeSet<_>>();
        let paths = paths
            .into_iter()
            .map(|path| canonical_or_original(&path))
            .filter(|path| {
                !loaded_paths.contains(path)
                    && self.pending_dbc_imports.insert((generation, path.clone()))
            })
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return;
        }

        self.dbc_error = None;
        let sender = self.dbc_import_sender.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let results = paths
                .into_iter()
                .map(|path| {
                    let result = parse_dbc(&path).map_err(|error| error.to_string());
                    (path, result)
                })
                .collect();
            if sender.send((generation, results)).is_err() {
                tracing::debug!("DBC import result receiver closed");
            }
            ctx.request_repaint();
        });
    }

    fn poll_dbc_import_results(&mut self) {
        loop {
            match self.dbc_import_receiver.try_recv() {
                Ok((generation, results)) => {
                    for (path, result) in results {
                        if generation == self.dbc_import_generation {
                            self.ready_dbc_imports.push_back((generation, path, result));
                        } else {
                            self.pending_dbc_imports.remove(&(generation, path));
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("DBC import worker result channel disconnected");
                    break;
                }
            }
        }

        if self.session.snapshot().playback.state != canscope_app_core::PlaybackStatus::Stopped {
            return;
        }

        let mut errors = Vec::new();
        while let Some((generation, path, result)) = self.ready_dbc_imports.pop_front() {
            self.pending_dbc_imports.remove(&(generation, path.clone()));
            if generation != self.dbc_import_generation {
                continue;
            }
            let result = result.and_then(|dbc| {
                self.session
                    .import_parsed_dbc(&path, dbc)
                    .map_err(|error| error.to_string())
            });
            if let Err(error) = result {
                let message = format!("{}: {error}", path.display());
                tracing::error!(error = %message, "failed to import DBC");
                errors.push(message);
            }
        }
        if !errors.is_empty() {
            self.dbc_error = Some(errors.join("\n"));
        }
    }

    fn poll_dbc_file_dialog_results(&mut self) {
        loop {
            match self.dbc_file_dialog_receiver.try_recv() {
                Ok(paths) => self.begin_dbc_import(paths),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    tracing::error!("DBC file dialog result channel disconnected");
                    break;
                }
            }
        }
    }

    fn dispatch_events(&mut self, events: Vec<Event>) {
        for event in events {
            if self.trace_load_feedback.is_active() {
                break;
            }
            match event {
                Event::PlaybackCommandRequested(command) => {
                    let result = match command {
                        PlaybackCommand::Play => self.session.play().map(|_| None),
                        PlaybackCommand::Pause => {
                            self.session.pause();
                            Ok(None)
                        }
                        PlaybackCommand::Stop => {
                            self.session.stop();
                            Ok(None)
                        }
                        PlaybackCommand::Seek { timestamp } => {
                            self.session.seek_to(timestamp).map(|_| None)
                        }
                        PlaybackCommand::StepForward => {
                            self.session.step_forward().map(|tick| tick.map(|_| ()))
                        }
                        PlaybackCommand::StepBack => {
                            self.session.step_back().map(|tick| tick.map(|_| ()))
                        }
                        PlaybackCommand::SetSpeed(speed) => {
                            self.session.set_speed(speed);
                            Ok(None)
                        }
                        PlaybackCommand::SetLoop(enabled) => {
                            self.session.set_loop(enabled);
                            Ok(None)
                        }
                        PlaybackCommand::SetPlaybackMode(mode) => {
                            self.session.set_playback_mode(mode);
                            Ok(None)
                        }
                        PlaybackCommand::SetLoopScope(scope) => {
                            self.session.set_loop_scope(scope);
                            Ok(None)
                        }
                        PlaybackCommand::OpenFileDialog => {
                            self.open_trace_file_dialog();
                            Ok(None)
                        }
                        PlaybackCommand::OpenFolderDialog => {
                            self.open_trace_folder_dialog();
                            Ok(None)
                        }
                        PlaybackCommand::AddFiles(paths) => {
                            self.begin_add_trace_files(paths);
                            Ok(None)
                        }
                        PlaybackCommand::RemovePlaylistEntries(indices) => {
                            self.session.remove_playlist_entries(&indices).map(|_| None)
                        }
                        PlaybackCommand::ReorderPlaylistEntry { from, to } => {
                            self.session.reorder_playlist_entry(from, to).map(|_| None)
                        }
                        PlaybackCommand::SetPlaylistEntryEnabled { index, enabled } => self
                            .session
                            .set_playlist_entry_enabled(index, enabled)
                            .map(|_| None),
                        PlaybackCommand::SetPlaylistEntryOffsets { index, start, end } => self
                            .session
                            .set_playlist_entry_offsets(index, start, end)
                            .map(|_| None),
                        PlaybackCommand::SetFileChannelMapping {
                            file_path,
                            mappings,
                        } => self
                            .session
                            .set_file_channel_mapping(&file_path, mappings)
                            .map(|_| None),
                    };
                    if let Err(error) = result {
                        tracing::error!(error = %error, "playback command failed");
                    }
                }
                Event::DbcCommandRequested(command) => {
                    let result = match command {
                        DbcCommand::OpenFileDialog => {
                            self.open_dbc_file_dialog();
                            Ok(())
                        }
                        DbcCommand::Import(path) => {
                            self.begin_dbc_import([path]);
                            Ok(())
                        }
                        DbcCommand::Remove(path) => self.session.remove_dbc(path).map(|_| ()),
                        DbcCommand::SetChannelBindings {
                            bus_id,
                            enabled,
                            paths,
                        } => self.session.bind_dbc(bus_id, enabled, paths).map(|_| ()),
                        DbcCommand::RemoveChannel(bus_id) => {
                            self.session.remove_channel(bus_id).map(|_| ())
                        }
                        DbcCommand::SetConflictPolicy(policy) => {
                            self.session.set_conflict_policy(policy).map(|_| ())
                        }
                    };
                    match result {
                        Ok(()) => self.dbc_error = None,
                        Err(error) => {
                            let message = error.to_string();
                            tracing::error!(error = %message, "DBC command failed");
                            self.dbc_error = Some(message);
                        }
                    }
                }
                Event::ChartSignalsChanged => {
                    let signals = self
                        .state
                        .chart
                        .as_ref()
                        .map_or_else(Vec::new, |chart| chart.signals.clone());
                    if let Err(error) = self.session.select_signals(signals.clone()) {
                        tracing::error!(error = %error, "failed to register selected chart signals");
                    }
                    self.chart_client.set_signals(signals);
                }
                Event::FrameFilterChanged(filter) => {
                    self.frame_table_state.filter = filter;
                }
                Event::ProjectChanged => {
                    self.session
                        .update_project_editor_fields(&self.state.session.project.config);
                }
                Event::OpenProjectRequested => self.open_project_file_dialog(),
                Event::ExportRuntimeLogsRequested => self.open_runtime_log_export_dialog(),
                Event::SettingsRequested => self.open_settings(),
                Event::NewProjectRequested => self.request_new_project(),
                Event::SaveProjectRequested => self.save_project(false),
                Event::SaveProjectAsRequested => self.save_project(true),
                _ => {}
            }
        }
    }
}

fn collect_trace_files(folder: PathBuf) -> Result<Vec<PathBuf>, String> {
    let mut pending = vec![folder];
    let mut files = Vec::new();
    while let Some(path) = pending.pop() {
        let entries =
            std::fs::read_dir(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", path.display()))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        extension.eq_ignore_ascii_case("asc")
                            || extension.eq_ignore_ascii_case("csv")
                    })
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn load_project_bundle(path: PathBuf) -> Result<LoadedProject, String> {
    let project = config::load_project(&path).map_err(|error| error.to_string())?;
    let project_parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut parsed_dbcs = Vec::new();
    let mut seen_dbcs = BTreeSet::new();
    for dbc_path in &project.dbc_resources {
        let dbc_path = resolve_project_path(project_parent, dbc_path);
        if !dbc_path.is_file() || !seen_dbcs.insert(dbc_path.clone()) {
            continue;
        }
        let dbc = parse_dbc(&dbc_path)
            .map_err(|error| format!("解析 DBC {} 失败：{error}", dbc_path.display()))?;
        parsed_dbcs.push((dbc_path, dbc));
    }

    Ok(LoadedProject {
        path,
        project,
        parsed_dbcs,
    })
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn with_project_extension(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .is_some_and(|extension| extension == "canscope")
    {
        path
    } else {
        path.with_extension("canscope")
    }
}

fn startup_screen(has_startup_files: bool, bench_active: bool) -> Screen {
    if has_startup_files || bench_active {
        Screen::Workspace
    } else {
        Screen::Welcome
    }
}

fn restore_project_path(
    restore_enabled: bool,
    has_startup_files: bool,
    bench_active: bool,
    recent_projects: &[RecentProjectEntry],
) -> Option<PathBuf> {
    if restore_enabled && !has_startup_files && !bench_active {
        recent_projects
            .first()
            .map(|project| PathBuf::from(&project.path))
    } else {
        None
    }
}

fn cancel_close_for_dirty_project(
    ctx: &egui::Context,
    project_dirty: bool,
    close_approved: bool,
) -> bool {
    let close_requested = ctx.input(|input| input.viewport().close_requested());
    if close_requested && project_dirty && !close_approved {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        true
    } else {
        false
    }
}

fn handle_close_request(
    ctx: &egui::Context,
    close_requested: bool,
    project_dirty: bool,
    close_approved: bool,
    persist_layout: impl FnOnce(),
) -> bool {
    let close_cancelled = cancel_close_for_dirty_project(ctx, project_dirty, close_approved);
    if close_requested && !close_cancelled {
        persist_layout();
    }
    close_cancelled
}

fn apply_saved_project_snapshot(
    state: &mut AppState,
    snapshot: canscope_app_core::SessionSnapshot,
) {
    state.session.project.dirty = false;
    state.apply(Command::SetSessionSnapshot(Box::new(snapshot)));
}

fn unsaved_close_action_button(
    ui: &mut egui::Ui,
    label: &str,
    foreground: egui::Color32,
    fill: egui::Color32,
    hover_fill: egui::Color32,
) -> egui::Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = fill;
        visuals.widgets.hovered.weak_bg_fill = hover_fill;
        visuals.widgets.active.weak_bg_fill = hover_fill;
        ui.add(
            egui::Button::new(egui::RichText::new(label).color(foreground))
                .stroke(egui::Stroke::NONE)
                .corner_radius(egui::CornerRadius::same(4))
                .min_size(egui::vec2(0.0, 28.0)),
        )
    })
    .inner
}

fn show_unsaved_close_dialog(
    ctx: &egui::Context,
    project_name: &str,
) -> Option<ProjectSwitchDecision> {
    let palette = crate::theme::palette(ctx);
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        return Some(ProjectSwitchDecision::Cancel);
    }

    let mut decision = None;
    let width = (ctx.content_rect().width() * 0.9).min(420.0);
    egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
        "unsaved-app-close-modal",
    )))
    .backdrop_color(egui::Color32::from_black_alpha(51))
    .frame(
        egui::Frame::new()
            .fill(palette.bg_secondary)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(0)),
    )
    .show(ctx, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.vertical(|ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(22, 16))
                .show(ui, |ui| ui.heading("未保存的更改"));
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(22, 0))
                .show(ui, |ui| {
                    let project_name = if project_name.is_empty() {
                        "未命名"
                    } else {
                        project_name
                    };
                    ui.label(format!(
                        "工程 \"{project_name}\" 有未保存的更改，是否在关闭前保存？"
                    ));
                });
            ui.add_space(16.0);
            ui.separator();
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(22, 14))
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::ui::components::button(
                            ui,
                            "取消",
                            crate::ui::components::ButtonVariant::Default,
                        )
                        .clicked()
                        {
                            decision = Some(ProjectSwitchDecision::Cancel);
                        }
                        let error_fill = egui::Color32::from_rgba_unmultiplied(
                            palette.error.r(),
                            palette.error.g(),
                            palette.error.b(),
                            51,
                        );
                        let error_hover_fill = egui::Color32::from_rgba_unmultiplied(
                            palette.error.r(),
                            palette.error.g(),
                            palette.error.b(),
                            82,
                        );
                        if unsaved_close_action_button(
                            ui,
                            "放弃",
                            palette.error,
                            error_fill,
                            error_hover_fill,
                        )
                        .clicked()
                        {
                            decision = Some(ProjectSwitchDecision::Discard);
                        }
                        if unsaved_close_action_button(
                            ui,
                            "保存并关闭",
                            palette.accent_foreground,
                            palette.accent,
                            palette.accent_hover,
                        )
                        .clicked()
                        {
                            decision = Some(ProjectSwitchDecision::Save);
                        }
                    });
                });
        });
    });
    decision
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectOpenGate {
    ConfirmStop,
    ConfirmUnsaved,
    Load,
}

fn project_open_gate(playing: bool, project_dirty: bool) -> ProjectOpenGate {
    if playing {
        ProjectOpenGate::ConfirmStop
    } else if project_dirty {
        ProjectOpenGate::ConfirmUnsaved
    } else {
        ProjectOpenGate::Load
    }
}

fn empty_project_for_path(path: &std::path::Path) -> ProjectConfig {
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "未命名工程".into());
    let now = config::current_timestamp();
    ProjectConfig {
        name,
        created_at: now.clone(),
        modified_at: now,
        playlist: Some(Vec::new()),
        ..ProjectConfig::default()
    }
}

fn default_documents_directory() -> String {
    directories::UserDirs::new()
        .map(|user_dirs| {
            user_dirs
                .document_dir()
                .unwrap_or_else(|| user_dirs.home_dir())
                .display()
                .to_string()
        })
        .unwrap_or_default()
}

fn apply_new_project_template(state: &mut AppState, template: ui::backstage::NewProjectTemplate) {
    state.panels.clear();
    state.chart = None;
    match template {
        ui::backstage::NewProjectTemplate::CanAnalysis => {
            state.apply(Command::OpenPanel(PanelKind::FrameMonitor));
            state.apply(Command::OpenPanel(PanelKind::Resource));
        }
        ui::backstage::NewProjectTemplate::DbcSignalAnalysis => {
            state.apply(Command::OpenPanel(PanelKind::Chart));
            state.apply(Command::OpenPanel(PanelKind::Resource));
        }
        ui::backstage::NewProjectTemplate::BlankWorkspace => {
            state.apply(Command::OpenPanel(PanelKind::Resource));
        }
    }
}

fn collect_available_signal_groups(
    session: &SessionRuntime,
) -> Vec<canscope_app_core::DbcSignalGroup> {
    (0..16)
        .flat_map(|bus_id| session.dbc_signal_groups(bus_id))
        .collect()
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
    use canscope_app_core::ChartViewJson;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn project_stays_out_of_workspace_until_trace_scanning_finishes() {
        let indexing = canscope_app_core::LoadState::Indexing {
            indexed_frames: 100,
            current_file: "capture.asc".into(),
            current_index: 1,
            total_files: 2,
        };

        assert!(!project_open_scan_finished(
            Some(ProjectOpenStage::Scanning),
            &indexing
        ));
        assert!(project_open_scan_finished(
            Some(ProjectOpenStage::Scanning),
            &canscope_app_core::LoadState::Ready
        ));
        assert!(!project_open_scan_finished(
            Some(ProjectOpenStage::Loading),
            &canscope_app_core::LoadState::Ready
        ));
    }

    #[test]
    fn trace_load_feedback_shows_after_delay_and_clears_when_idle() {
        let started_at = Instant::now();
        let mut feedback = TraceLoadFeedback::default();
        feedback.begin(started_at);

        assert!(feedback.is_active());
        assert!(
            !feedback.should_show_overlay(
                started_at + TRACE_LOAD_FEEDBACK_DELAY - Duration::from_nanos(1)
            )
        );
        assert!(feedback.should_show_overlay(started_at + TRACE_LOAD_FEEDBACK_DELAY));

        feedback.sync(false);
        assert!(!feedback.is_active());
    }

    #[test]
    fn trace_load_feedback_spans_folder_scan_and_indexing() {
        let mut feedback = TraceLoadFeedback::default();
        feedback.begin_folder_scan(Instant::now());

        feedback.finish_folder_scan();
        feedback.sync(true);
        assert!(feedback.is_active());

        feedback.sync(false);
        assert!(!feedback.is_active());
    }

    #[test]
    fn chart_view_json_restores_and_saves_every_display_option() {
        let settings = ChartViewJson {
            time_format: "relative-days".into(),
            view_mode: "stacked".into(),
            grid_enabled: false,
            sample_markers: true,
            snap_to_samples: false,
            y_auto_fit: false,
            y_axis_viewport_width: 144.0,
        };
        let mut view = canscope_app_core::ChartViewState::default();

        settings.apply_to_state(&mut view);
        assert_eq!(view.lanes, canscope_app_core::LaneMode::Split);
        assert_eq!(
            view.time_format,
            canscope_app_core::TimeFormat::RelativeDays
        );
        assert!(!view.grid_enabled);
        assert!(view.sample_markers);
        assert!(!view.snap_to_samples);
        assert!(!view.y_auto_fit);
        assert_eq!(view.y_axis_viewport_width, 144.0);

        let mut restored = ChartViewJson::default();
        restored.update_from_state(&view);
        assert_eq!(restored, settings);
    }

    #[test]
    fn chart_view_json_restores_absolute_time_format() {
        let settings = ChartViewJson {
            time_format: "absolute".into(),
            ..ChartViewJson::default()
        };
        let mut view = canscope_app_core::ChartViewState::default();

        settings.apply_to_state(&mut view);
        assert_eq!(view.time_format, canscope_app_core::TimeFormat::Absolute);

        let mut restored = ChartViewJson::default();
        restored.update_from_state(&view);
        assert_eq!(restored.time_format, "absolute");
    }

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
    fn project_save_path_gets_canscope_extension() {
        assert_eq!(
            with_project_extension(PathBuf::from("/tmp/sample")),
            PathBuf::from("/tmp/sample.canscope")
        );
        assert_eq!(
            with_project_extension(PathBuf::from("/tmp/sample.canscope")),
            PathBuf::from("/tmp/sample.canscope")
        );
    }

    #[test]
    fn project_bundle_preparses_relative_dbc_resources() {
        let directory = std::env::temp_dir().join(format!(
            "canscope_project_dbc_bundle_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let dbc_path = directory.join("signals.dbc");
        let project_path = directory.join("session.canscope");
        std::fs::write(
            &dbc_path,
            "BO_ 256 Engine: 1 ECU\n SG_ Speed : 0|8@1+ (1,0) [0|255] \"km/h\" ECU\n",
        )
        .unwrap();
        config::save_project(
            &project_path,
            &ProjectConfig {
                dbc_resources: vec!["signals.dbc".into()],
                ..ProjectConfig::default()
            },
        )
        .unwrap();

        let loaded = load_project_bundle(project_path.clone()).unwrap();
        assert_eq!(loaded.path, project_path);
        assert_eq!(loaded.parsed_dbcs.len(), 1);
        assert_eq!(
            loaded.parsed_dbcs[0].0,
            std::fs::canonicalize(&dbc_path).unwrap()
        );
        assert_eq!(loaded.parsed_dbcs[0].1.messages[0].name, "Engine");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn startup_defaults_to_welcome_unless_inputs_or_bench_are_present() {
        assert_eq!(startup_screen(false, false), Screen::Welcome);
        assert_eq!(startup_screen(true, false), Screen::Workspace);
        assert_eq!(startup_screen(false, true), Screen::Workspace);
    }

    #[test]
    fn last_project_restore_only_applies_without_explicit_startup_inputs() {
        let recent = [RecentProjectEntry {
            name: "Engine".into(),
            path: "/tmp/engine.canscope".into(),
            opened_at: String::new(),
        }];

        assert_eq!(
            restore_project_path(true, false, false, &recent),
            Some(PathBuf::from("/tmp/engine.canscope"))
        );
        assert_eq!(restore_project_path(false, false, false, &recent), None);
        assert_eq!(restore_project_path(true, true, false, &recent), None);
        assert_eq!(restore_project_path(true, false, true, &recent), None);
    }

    #[test]
    fn new_project_starts_empty_and_uses_the_selected_file_name() {
        let project = empty_project_for_path(std::path::Path::new("/tmp/drive-cycle.canscope"));

        assert_eq!(project.name, "drive-cycle");
        assert!(project.dbc_resources.is_empty());
        assert!(project.dbc_bindings.is_empty());
        assert!(project.channel_ids.is_empty());
        assert!(project.playlist.as_ref().unwrap().is_empty());
        assert!(!project.created_at.is_empty());
        assert_eq!(project.created_at, project.modified_at);
    }

    #[test]
    fn new_project_templates_open_their_initial_panels() {
        let cases = [
            (
                ui::backstage::NewProjectTemplate::CanAnalysis,
                vec![PanelKind::FrameMonitor, PanelKind::Resource],
            ),
            (
                ui::backstage::NewProjectTemplate::DbcSignalAnalysis,
                vec![PanelKind::Chart, PanelKind::Resource],
            ),
            (
                ui::backstage::NewProjectTemplate::BlankWorkspace,
                vec![PanelKind::Resource],
            ),
        ];

        for (template, expected) in cases {
            let mut state = AppState::default();
            state.apply(Command::OpenPanel(PanelKind::Playback));

            apply_new_project_template(&mut state, template);

            let actual: Vec<_> = state.panels.iter().map(|panel| panel.kind).collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn dirty_project_close_request_is_cancelled_for_confirmation() {
        let context = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events = vec![egui::ViewportEvent::Close];
        let mut cancelled = false;
        let mut layout_saved = false;

        let mut output = context.run_ui(input, |_| {
            cancelled = handle_close_request(&context, true, true, false, || layout_saved = true);
        });
        let sent_cancel_close = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands
            .contains(&egui::ViewportCommand::CancelClose);
        output.textures_delta.clear();
        assert!(cancelled);
        assert!(
            !layout_saved,
            "cancelled close requests must not save the workspace layout"
        );
        assert!(
            sent_cancel_close,
            "dirty close requests must be cancelled before showing confirmation"
        );
    }

    #[test]
    fn approved_dirty_project_close_request_is_not_cancelled_again() {
        let context = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events = vec![egui::ViewportEvent::Close];
        let mut cancelled = true;
        let mut layout_saved = false;

        let mut output = context.run_ui(input, |_| {
            cancelled = handle_close_request(&context, true, true, true, || layout_saved = true);
        });
        let sent_cancel_close = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands
            .contains(&egui::ViewportCommand::CancelClose);
        output.textures_delta.clear();
        assert!(!cancelled);
        assert!(layout_saved);
        assert!(
            !sent_cancel_close,
            "an explicitly approved dirty close must not be cancelled"
        );
    }

    #[test]
    fn clean_close_persists_workspace_layout_without_confirmation() {
        let context = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events = vec![egui::ViewportEvent::Close];
        let mut layout_saved = false;

        let mut output = context.run_ui(input, |_| {
            let cancelled =
                handle_close_request(&context, true, false, false, || layout_saved = true);
            assert!(!cancelled);
        });
        output.textures_delta.clear();

        assert!(layout_saved);
    }

    #[test]
    fn saving_project_clears_dirty_editor_state_before_snapshot_sync() {
        let mut state = AppState::default();
        state.session.project.dirty = true;
        state.session.project.config.name = "未保存名称".into();
        let mut snapshot = state.session.clone();
        snapshot.project.dirty = false;
        snapshot.project.config.name = "已保存名称".into();

        apply_saved_project_snapshot(&mut state, snapshot);

        assert!(!state.session.project.dirty);
        assert_eq!(state.session.project.config.name, "已保存名称");
    }

    #[test]
    fn unsaved_app_close_dialog_uses_escape_to_cancel() {
        let context = egui::Context::default();
        let mut decision = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            decision = show_unsaved_close_dialog(ui.ctx(), "示例工程");
        });
        output.textures_delta.clear();
        assert!(decision.is_none());

        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            decision = show_unsaved_close_dialog(ui.ctx(), "示例工程");
        });
        output.textures_delta.clear();
        assert!(matches!(decision, Some(ProjectSwitchDecision::Cancel)));
    }

    #[test]
    fn unsaved_app_close_dialog_discard_button_discards() {
        let mut decision = None;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                if let Some(selected) = show_unsaved_close_dialog(ui.ctx(), "示例工程") {
                    decision = Some(selected);
                }
            });

        harness.get_by_label("放弃").click();
        harness.run();
        drop(harness);
        assert!(matches!(decision, Some(ProjectSwitchDecision::Discard)));
    }

    #[test]
    fn unsaved_app_close_dialog_save_button_requests_save() {
        let mut decision = None;
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                if let Some(selected) = show_unsaved_close_dialog(ui.ctx(), "示例工程") {
                    decision = Some(selected);
                }
            });

        harness.get_by_label("保存并关闭").click();
        harness.run();
        drop(harness);
        assert!(matches!(decision, Some(ProjectSwitchDecision::Save)));
    }

    #[test]
    fn unsaved_close_action_button_receives_pointer_hover() {
        let hovered = std::cell::Cell::new(false);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                let response = unsaved_close_action_button(
                    ui,
                    "保存并关闭",
                    theme::ACCENT_FOREGROUND,
                    theme::ACCENT,
                    theme::ACCENT_HOVER,
                );
                hovered.set(response.hovered());
            });

        harness.get_by_label("保存并关闭").hover();
        harness.run();
        drop(harness);
        assert!(hovered.get());
    }

    #[test]
    fn project_open_prompts_to_stop_before_checking_unsaved_changes() {
        assert_eq!(project_open_gate(true, false), ProjectOpenGate::ConfirmStop);
        assert_eq!(project_open_gate(true, true), ProjectOpenGate::ConfirmStop);
        assert_eq!(
            project_open_gate(false, true),
            ProjectOpenGate::ConfirmUnsaved
        );
        assert_eq!(project_open_gate(false, false), ProjectOpenGate::Load);
    }

    #[test]
    fn clean_project_close_request_is_not_cancelled() {
        let context = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events = vec![egui::ViewportEvent::Close];
        let mut cancelled = true;

        let mut output = context.run_ui(input, |_| {
            cancelled = cancel_close_for_dirty_project(&context, false, false);
        });
        let sent_cancel_close = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands
            .contains(&egui::ViewportCommand::CancelClose);
        output.textures_delta.clear();
        assert!(!cancelled);
        assert!(!sent_cancel_close);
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
