use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError};
use std::thread;
use std::time::Duration;

use canscope_app_core::{
    AppState, Command, Event, FrameColumn, FrameDirection, FrameFilter, FramePage, FrameRow,
    FrameTimeFormat, FrameType, LoadState, PanelKind, PlaybackDriver, PlaybackStatus,
    SourceQuerySnapshot, format_frame_time, matches_trace_filter_with_time,
};
use egui::{Align, Layout, Sense, Ui, UiBuilder, Vec2};
use egui_lucide::Lucide;

use crate::data::session_runtime::{FrameLog, SessionRuntime};
#[cfg(test)]
use crate::theme::TEXT_SECONDARY;
use crate::theme::{cjk_font, mono_font, sans_font};
use crate::ui::frame_table_settings::FrameTableSettingsWindow;

const ROW_HEIGHT: f32 = 28.0;
const STATUSBAR_HEIGHT: f32 = 24.0;
const UTILITY_COLUMN_WIDTH: f32 = 22.0;
const FILTER_BAR_HEIGHT: f32 = 24.0;
const SOURCE_PAGE_SIZE: usize = 512;
const FILTER_DEBOUNCE_SECONDS: f64 = 0.2;
const DATA_BYTE_WIDTH: f32 = 17.0;
const DATA_CELL_LEFT_PADDING: f32 = 10.0;
const DATA_CELL_RIGHT_PADDING: f32 = 2.0;

#[derive(Clone)]
struct SourceRequestTag {
    token: u64,
    filter: FrameFilter,
    revision: u64,
    offset: u64,
}

struct SourcePageRequest {
    tag: SourceRequestTag,
    snapshot: Arc<SourceQuerySnapshot>,
}

struct SourcePageResponse {
    tag: SourceRequestTag,
    result: Result<FramePage, String>,
}

#[derive(Clone)]
struct PausedSourceQuery {
    filter: FrameFilter,
    revision: u64,
    snapshot: Option<Arc<SourceQuerySnapshot>>,
}

struct SourceQueryWorker {
    requests: SyncSender<SourcePageRequest>,
    responses: Receiver<SourcePageResponse>,
    _thread: thread::JoinHandle<()>,
}

impl SourceQueryWorker {
    fn new(ctx: egui::Context) -> std::io::Result<Self> {
        let (request_sender, request_receiver) =
            std::sync::mpsc::sync_channel::<SourcePageRequest>(1);
        let (response_sender, response_receiver) =
            std::sync::mpsc::sync_channel::<SourcePageResponse>(1);
        let worker_thread = thread::Builder::new()
            .name("frame-source-query".into())
            .spawn(move || {
                let mut driver: Option<PlaybackDriver> = None;
                let mut revision = None;
                while let Ok(request) = request_receiver.recv() {
                    if revision != Some(request.snapshot.revision()) {
                        match request.snapshot.open_driver() {
                            Ok(opened) => {
                                revision = Some(opened.source_query_revision());
                                driver = Some(opened);
                            }
                            Err(error) => {
                                let response = SourcePageResponse {
                                    tag: request.tag,
                                    result: Err(error.to_string()),
                                };
                                if response_sender.send(response).is_err() {
                                    break;
                                }
                                ctx.request_repaint();
                                continue;
                            }
                        }
                    }
                    let result = driver.as_ref().map_or_else(
                        || Err("查询工作线程未能初始化播放数据源".into()),
                        |driver| {
                            driver
                                .query_frame_page(
                                    &request.tag.filter,
                                    request.tag.offset,
                                    SOURCE_PAGE_SIZE,
                                )
                                .map_err(|error| error.to_string())
                        },
                    );
                    if response_sender
                        .send(SourcePageResponse {
                            tag: request.tag,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self {
            requests: request_sender,
            responses: response_receiver,
            _thread: worker_thread,
        })
    }
}

#[derive(Default)]
pub struct FrameTableState {
    pub filter: FrameFilter,
    pending_filter: FrameFilter,
    applied_filter: FrameFilter,
    filter_changed_at: f64,
    cached_filter: Option<FrameFilter>,
    matching_sequences: VecDeque<u64>,
    matching_max_payload_len: usize,
    scanned_until: u64,
    source_filter: Option<FrameFilter>,
    source_revision: u64,
    source_page: Option<FramePage>,
    source_max_payload_len: usize,
    source_total: Option<u64>,
    requested_source_page: Option<u64>,
    source_request_token: u64,
    dispatched_source_token: Option<u64>,
    source_query_snapshot: Option<Arc<SourceQuerySnapshot>>,
    source_query_worker: Option<SourceQueryWorker>,
    source_error: Option<String>,
    table_paused: bool,
    paused_snapshot: Option<FrameLog>,
    display_snapshot: Option<Arc<FrameLog>>,
    last_snapshot_update: Option<f64>,
    paused_source_query: Option<PausedSourceQuery>,
    paused_highlight_sequences: BTreeSet<u64>,
    clear_confirm_until: Option<f64>,
    search: String,
    search_case_sensitive: bool,
    search_whole_word: bool,
    search_open: bool,
    filter_bar_open: bool,
    search_focus_requested: bool,
    cached_search: Option<(String, bool, bool)>,
    search_matches: VecDeque<u64>,
    search_scanned_until: u64,
    search_result_index: Option<usize>,
    selected_indices: BTreeSet<usize>,
    marked_indices: BTreeSet<usize>,
    selection_anchor: Option<usize>,
    selected_row: Option<FrameRow>,
    selected_previous_timestamp: Option<f64>,
    selected_byte_index: Option<usize>,
    show_properties: bool,
    property_panel_width: Option<f32>,
    property_panel_split: Option<f32>,
    scroll_to_index: Option<usize>,
    auto_follow_offset: Option<f32>,
    last_seen_sequence: u64,
    last_frame_by_key: HashMap<(u8, u32, bool), (u64, canscope_core::CanFrame)>,
    changed_by_sequence: HashMap<u64, (u64, f64)>,
    decoded_cache: HashMap<
        (u64, u8, u32, bool, [u8; 64]),
        Result<Vec<canscope_app_core::DecodedSignal>, String>,
    >,
    expanded_rows: BTreeMap<usize, Vec<canscope_app_core::DecodedSignal>>,
    resizing_column: Option<usize>,
    decoded_cache_revision: Option<u64>,
    pub clear_requested: bool,
    settings_window: FrameTableSettingsWindow,
}

impl FrameTableState {
    fn refresh_display_snapshot(&mut self, log: &FrameLog, now: f64, refresh_rate: u8) {
        if self.table_paused {
            return;
        }
        let refresh_interval = 1.0 / f64::from(refresh_rate.clamp(1, 30));
        if self.display_snapshot.is_none()
            || self
                .last_snapshot_update
                .is_none_or(|last| now - last >= refresh_interval)
        {
            self.display_snapshot = Some(Arc::new(log.clone()));
            self.last_snapshot_update = Some(now);
        }
    }

    fn freeze_source_query(&mut self, current_revision: u64) {
        let filter = self
            .source_filter
            .clone()
            .and_then(|filter| source_query_filter(&filter))
            .or_else(|| source_query_filter(&self.applied_filter));
        self.paused_source_query = filter.map(|filter| {
            let revision = if self.source_filter.as_ref() == Some(&filter) {
                self.source_revision
            } else {
                current_revision
            };
            let snapshot = (self.source_revision == revision)
                .then(|| self.source_query_snapshot.clone())
                .flatten();
            PausedSourceQuery {
                filter,
                revision,
                snapshot,
            }
        });
    }

    fn freeze_highlights(&mut self, now: f64) {
        self.paused_highlight_sequences = self
            .changed_by_sequence
            .iter()
            .filter(|(_, (_, changed_at))| {
                let age = now - changed_at;
                (0.0..0.8).contains(&age)
            })
            .map(|(sequence, _)| *sequence)
            .collect();
    }

    fn update_debounced_filter(&mut self, now: f64) -> Option<f64> {
        if self.pending_filter != self.filter {
            self.pending_filter.clone_from(&self.filter);
            self.filter_changed_at = now;
        }

        if self.applied_filter == self.pending_filter {
            return None;
        }

        let remaining = FILTER_DEBOUNCE_SECONDS - (now - self.filter_changed_at);
        if remaining <= 0.0 {
            self.applied_filter.clone_from(&self.pending_filter);
            None
        } else {
            Some(remaining)
        }
    }

    fn refresh(&mut self, log: &FrameLog, start_time: Option<&str>) {
        let first = log.first_sequence();
        let next = log.next_sequence();
        if self.cached_filter.as_ref() != Some(&self.applied_filter) {
            self.matching_sequences.clear();
            self.matching_max_payload_len = 0;
            self.scanned_until = first;
            self.cached_filter = Some(self.applied_filter.clone());
            self.selected_indices.clear();
            self.selection_anchor = None;
            self.expanded_rows.clear();
        } else {
            while self
                .matching_sequences
                .front()
                .is_some_and(|sequence| *sequence < first)
            {
                self.matching_sequences.pop_front();
            }
            self.scanned_until = self.scanned_until.max(first);
        }

        for sequence in self.scanned_until..next {
            if let Some(row) = log.row(sequence) {
                let formatted_time = if self.applied_filter.time_text.trim().is_empty() {
                    None
                } else {
                    let previous_timestamp = sequence
                        .checked_sub(1)
                        .and_then(|previous| log.row(previous))
                        .filter(|previous| previous.frame.same_identity(&row.frame))
                        .map(|previous| previous.frame.timestamp());
                    Some(format_frame_time(
                        row.frame.timestamp(),
                        previous_timestamp,
                        row.time_origin,
                        self.applied_filter.time_format,
                        row.start_time.as_deref().or(start_time),
                    ))
                };
                if matches_trace_filter_with_time(
                    &row.frame,
                    row.message_name.as_deref(),
                    &self.applied_filter,
                    formatted_time.as_deref(),
                ) {
                    self.matching_sequences.push_back(sequence);
                    self.matching_max_payload_len =
                        self.matching_max_payload_len.max(row.frame.payload().len());
                }
            }
        }
        self.scanned_until = next;
    }

    fn prepare_source_query(&mut self, revision: u64, filter: &FrameFilter) {
        if self.source_filter.as_ref() != Some(filter) || self.source_revision != revision {
            if self.source_revision != revision {
                self.source_query_snapshot = None;
            }
            self.source_filter = Some(filter.clone());
            self.source_revision = revision;
            self.source_page = None;
            self.source_max_payload_len = 0;
            self.source_total = None;
            self.requested_source_page = Some(0);
            self.source_request_token = self.source_request_token.wrapping_add(1);
            self.dispatched_source_token = None;
            self.source_error = None;
            self.selected_indices.clear();
            self.selection_anchor = None;
            self.selected_row = None;
            self.selected_previous_timestamp = None;
            self.selected_byte_index = None;
            self.expanded_rows.clear();
        }
    }

    fn load_requested_source_page(
        &mut self,
        ui: &Ui,
        session: &SessionRuntime,
        filter: &FrameFilter,
    ) {
        if self.source_query_worker.is_none() {
            match SourceQueryWorker::new(ui.ctx().clone()) {
                Ok(worker) => self.source_query_worker = Some(worker),
                Err(error) => {
                    tracing::error!(%error, "failed to start frame source query worker");
                    self.source_error = Some(format!("启动报文查询工作线程失败：{error}"));
                    return;
                }
            }
        }
        let (responses, worker_disconnected) = {
            let worker = self
                .source_query_worker
                .as_ref()
                .expect("source query worker was initialized above");
            let mut responses = Vec::new();
            let mut worker_disconnected = false;
            loop {
                match worker.responses.try_recv() {
                    Ok(response) => responses.push(response),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        worker_disconnected = true;
                        break;
                    }
                }
            }
            (responses, worker_disconnected)
        };
        for response in responses {
            self.apply_source_page_response(response);
        }

        if worker_disconnected
            && self.requested_source_page.is_some()
            && self.source_error.is_none()
        {
            self.source_error = Some("源查询工作线程已停止".into());
        }

        if self.source_error.is_none()
            && let Some(offset) = self.requested_source_page
            && self.dispatched_source_token != Some(self.source_request_token)
        {
            let tag = SourceRequestTag {
                token: self.source_request_token,
                filter: filter.clone(),
                revision: self.source_revision,
                offset,
            };
            let snapshot = self
                .source_query_snapshot
                .get_or_insert_with(|| Arc::new(session.source_query_snapshot()))
                .clone();
            let request = SourcePageRequest { tag, snapshot };
            match self
                .source_query_worker
                .as_ref()
                .expect("worker was initialized above")
                .requests
                .try_send(request)
            {
                Ok(()) => self.dispatched_source_token = Some(self.source_request_token),
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    self.source_error = Some("源查询工作线程已停止".into());
                }
            }
        }
    }

    fn apply_source_page_response(&mut self, response: SourcePageResponse) {
        if self.dispatched_source_token == Some(response.tag.token) {
            self.dispatched_source_token = None;
        }
        if response.tag.token != self.source_request_token
            || self.source_filter.as_ref() != Some(&response.tag.filter)
            || self.source_revision != response.tag.revision
            || self.requested_source_page != Some(response.tag.offset)
        {
            return;
        }
        match response.result {
            Ok(page) => {
                self.source_total.get_or_insert(page.total);
                self.source_max_payload_len = self.source_max_payload_len.max(
                    page.rows
                        .iter()
                        .map(|row| row.frame.payload().len())
                        .max()
                        .unwrap_or_default(),
                );
                self.source_page = Some(page);
                self.requested_source_page = None;
            }
            Err(error) => {
                tracing::error!(error, "frame source query failed");
                self.source_error = Some(error);
            }
        }
    }

    fn request_source_page(&mut self, offset: u64) {
        if self
            .source_page
            .as_ref()
            .is_none_or(|page| page.offset != offset)
            && self.requested_source_page != Some(offset)
            && self.source_error.is_none()
        {
            self.requested_source_page = Some(offset);
            self.source_request_token = self.source_request_token.wrapping_add(1);
            self.dispatched_source_token = None;
        }
    }

    fn refresh_search(&mut self, log: &FrameLog) {
        let first = log.first_sequence();
        let next = log.next_sequence();
        let search_config = (
            self.search.clone(),
            self.search_case_sensitive,
            self.search_whole_word,
        );
        if self.cached_search.as_ref() != Some(&search_config) {
            self.search_matches.clear();
            self.search_scanned_until = first;
            self.cached_search = Some(search_config);
            self.search_result_index = None;
        } else {
            while self
                .search_matches
                .front()
                .is_some_and(|sequence| *sequence < first)
            {
                self.search_matches.pop_front();
            }
            if self
                .search_result_index
                .is_some_and(|index| index >= self.search_matches.len())
            {
                self.search_result_index = self.search_matches.len().checked_sub(1);
            }
            self.search_scanned_until = self.search_scanned_until.max(first);
        }
        for sequence in self.search_scanned_until..next {
            if let Some(row) = log.row(sequence)
                && matches_search(
                    row,
                    &self.search,
                    self.search_case_sensitive,
                    self.search_whole_word,
                )
            {
                self.search_matches.push_back(sequence);
            }
        }
        self.search_scanned_until = next;
    }

    fn refresh_change_highlights(&mut self, log: &FrameLog, now: f64) {
        let first = log.first_sequence();
        let next = log.next_sequence();
        self.changed_by_sequence
            .retain(|sequence, _| *sequence >= first);
        self.last_frame_by_key
            .retain(|_, (sequence, _)| *sequence >= first);
        for sequence in self.last_seen_sequence.max(first)..next {
            let Some(row) = log.row(sequence) else {
                continue;
            };
            let Some(can_frame) = row.frame.can_frame() else {
                continue;
            };
            let key = (can_frame.bus_id, can_frame.can_id, can_frame.is_extended);
            let changed = self
                .last_frame_by_key
                .get(&key)
                .map(|(_, previous)| changed_can_byte_mask(can_frame, previous))
                .unwrap_or_default();
            if changed != 0 {
                self.changed_by_sequence.insert(sequence, (changed, now));
            }
            self.last_frame_by_key
                .insert(key, (sequence, can_frame.clone()));
        }
        self.last_seen_sequence = next;
    }
}

fn source_query_for_display(
    state: &FrameTableState,
    current_revision: u64,
) -> Option<PausedSourceQuery> {
    if state.table_paused {
        return state.paused_source_query.clone();
    }

    source_query_filter(&state.applied_filter).map(|filter| PausedSourceQuery {
        filter,
        revision: current_revision,
        snapshot: None,
    })
}

fn source_query_filter(filter: &FrameFilter) -> Option<FrameFilter> {
    let mut filter = filter.clone();
    if filter.time_text.trim().is_empty() {
        filter.time_format = FrameTimeFormat::default();
    }
    (filter != FrameFilter::default()).then_some(filter)
}

fn toolbar_menu_button(ui: &mut Ui, icon: Lucide, tooltip: &str, contents: impl FnOnce(&mut Ui)) {
    let palette = crate::theme::palette(ui.ctx());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.bg_stroke = egui::Stroke::NONE;
        widgets.hovered.bg_fill = palette.bg_tertiary;
        widgets.hovered.weak_bg_fill = palette.bg_tertiary;
        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, palette.border);
        widgets.active.bg_fill = palette.bg_tertiary;
        widgets.active.weak_bg_fill = palette.bg_tertiary;
        widgets.active.bg_stroke = egui::Stroke::new(1.0, palette.border);
        widgets.open.bg_fill = palette.bg_tertiary;
        widgets.open.weak_bg_fill = palette.bg_tertiary;
        widgets.open.bg_stroke = egui::Stroke::new(1.0, palette.border);

        let button = egui::Button::image(crate::ui::components::icon(ui, icon, 14.0).image())
            .right_text(crate::ui::components::icon(ui, Lucide::ChevronDown, 10.0).image())
            .min_size(egui::vec2(28.0, 28.0))
            .corner_radius(3.0);
        let (response, _) =
            egui::containers::menu::MenuButton::from_button(button).ui(ui, contents);
        let _ = response.on_hover_text(tooltip);
    });
}

fn render_toolbar(
    ui: &mut Ui,
    state: &mut FrameTableState,
    app_state: &mut AppState,
    display_log: &FrameLog,
    now: f64,
    revision: u64,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 6.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |toolbar| {
            toolbar.spacing_mut().item_spacing.x = 6.0;
            let button = |ui: &mut Ui, icon, color, label| {
                crate::ui::components::icon_button_ghost_with_color(
                    ui,
                    icon,
                    14.0,
                    color,
                    label,
                    palette.bg_tertiary,
                    egui::Stroke::new(1.0, palette.border),
                )
            };
            if button(
                toolbar,
                Lucide::SlidersHorizontal,
                if state.show_properties {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                "查看报文属性",
            )
            .clicked()
            {
                state.show_properties = !state.show_properties;
            }
            if button(
                toolbar,
                Lucide::Search,
                if state.search_open {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                "查找报文",
            )
            .clicked()
            {
                state.search_open = !state.search_open;
                state.search_focus_requested = state.search_open;
            }
            if state.clear_confirm_until.is_some_and(|until| now > until) {
                state.clear_confirm_until = None;
            }
            let clear_label = if state.clear_confirm_until.is_some() {
                "再次点击确认清空"
            } else {
                "清空"
            };
            if button(
                toolbar,
                Lucide::Eraser,
                if state.clear_confirm_until.is_some() {
                    palette.error
                } else {
                    palette.text_secondary
                },
                clear_label,
            )
            .clicked()
            {
                if state.clear_confirm_until.take().is_some() {
                    state.clear_requested = true;
                    state.paused_snapshot = None;
                    state.paused_source_query = None;
                    state.table_paused = false;
                    state.paused_highlight_sequences.clear();
                    state.last_snapshot_update = None;
                    state.selected_indices.clear();
                    state.selected_row = None;
                    state.selected_previous_timestamp = None;
                    state.selected_byte_index = None;
                    state.matching_sequences.clear();
                    state.search_matches.clear();
                    state.last_frame_by_key.clear();
                    state.changed_by_sequence.clear();
                } else {
                    state.clear_confirm_until = Some(now + 2.0);
                }
            }
            if button(
                toolbar,
                if state.table_paused {
                    Lucide::Play
                } else {
                    Lucide::Pause
                },
                if state.table_paused {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                if state.table_paused {
                    "继续表格"
                } else {
                    "暂停表格"
                },
            )
            .clicked()
            {
                state.table_paused = !state.table_paused;
                if state.table_paused {
                    state.paused_snapshot = Some(display_log.clone());
                    state.freeze_source_query(revision);
                    state.freeze_highlights(now);
                } else {
                    state.paused_snapshot = None;
                    state.paused_source_query = None;
                    state.paused_highlight_sequences.clear();
                    state.last_snapshot_update = None;
                }
            }
            toolbar_menu_button(toolbar, Lucide::ListClock, "时间显示格式", |ui| {
                for format in [
                    FrameTimeFormat::Absolute,
                    FrameTimeFormat::RelativeToStart,
                    FrameTimeFormat::RelativeToPrev,
                ] {
                    ui.selectable_value(
                        &mut app_state.settings.frame.time_format,
                        format,
                        time_format_label(format),
                    );
                }
            });
            if button(
                toolbar,
                Lucide::ArrowBigDownDash,
                if app_state.settings.frame.auto_scroll {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                if app_state.settings.frame.auto_scroll {
                    "关闭自动跟随"
                } else {
                    "开启自动跟随"
                },
            )
            .clicked()
            {
                app_state.settings.frame.auto_scroll = !app_state.settings.frame.auto_scroll;
            }
            if crate::ui::components::icon_button_ghost_with_color(
                toolbar,
                Lucide::Settings,
                16.0,
                palette.text_secondary,
                "打开报文监控设置",
                palette.bg_tertiary,
                egui::Stroke::new(1.0, palette.border),
            )
            .clicked()
            {
                state.settings_window.open(&app_state.settings.frame);
            }
        },
    );
}

fn render_filter_bar(
    ui: &mut Ui,
    filter: &mut FrameFilter,
    columns: &[FrameColumn],
    widths: &[f32],
    total_width: f32,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(total_width, FILTER_BAR_HEIGHT), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    let mut x = rect.left() + UTILITY_COLUMN_WIDTH;
    ui.painter().line_segment(
        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
        egui::Stroke::new(1.0, palette.border),
    );
    for column in columns {
        let column_width = widths[column_index(*column)];
        let cell_rect = egui::Rect::from_min_size(
            egui::pos2(x, rect.top()),
            Vec2::new(column_width, FILTER_BAR_HEIGHT),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(cell_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |cell| {
                cell.spacing_mut().item_spacing.x = 0.0;
                cell.spacing_mut().interact_size =
                    Vec2::new((column_width - 8.0).max(0.0), 22.0);
                cell.spacing_mut().button_padding = Vec2::ZERO;
                render_filter_cell(cell, filter, *column, column_width);
            },
        );
        x += column_width;
        ui.painter().line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.0, palette.border),
        );
    }
}

fn render_filter_cell(
    ui: &mut Ui,
    filter: &mut FrameFilter,
    column: FrameColumn,
    column_width: f32,
) {
    let input_width = (column_width - 8.0).max(0.0);
    ui.add_space(4.0);
    match column {
        FrameColumn::Time => render_filter_text_input(
            ui,
            &mut filter.time_text,
            "时间筛选",
            input_width,
            "frame-time-filter",
        ),
        FrameColumn::Channel => render_filter_text_input(
            ui,
            &mut filter.channel_text,
            "通道筛选",
            input_width,
            "frame-channel-filter",
        ),
        FrameColumn::CanId => render_filter_text_input(
            ui,
            &mut filter.can_id,
            "CAN ID筛选",
            input_width,
            "frame-can-id-filter",
        ),
        FrameColumn::Name => render_filter_text_input(
            ui,
            &mut filter.name,
            "报文名筛选",
            input_width,
            "frame-name-filter",
        ),
        FrameColumn::Type => {
            configure_filter_select(ui);
            let response = egui::ComboBox::from_id_salt("frame-type-filter")
                .selected_text(
                    egui::RichText::new(short_frame_type_label(filter.frame_type))
                        .font(sans_font(10.0, 400)),
                )
                .width(input_width)
                .height(144.0)
                .show_ui(ui, |ui| {
                    configure_filter_menu(ui);
                    for frame_type in [
                        FrameType::Any,
                        FrameType::Can,
                        FrameType::CanFd,
                        FrameType::Error,
                    ] {
                        ui.selectable_value(
                            &mut filter.frame_type,
                            frame_type,
                            frame_type_label(frame_type),
                        );
                    }
                })
                .response;
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "报文类型筛选")
            });
        }
        FrameColumn::Direction => {
            configure_filter_select(ui);
            let response = egui::ComboBox::from_id_salt("frame-direction-filter")
                .selected_text(
                    egui::RichText::new(short_direction_label(filter.direction))
                        .font(sans_font(10.0, 400)),
                )
                .width(input_width)
                .height(144.0)
                .show_ui(ui, |ui| {
                    configure_filter_menu(ui);
                    for direction in [FrameDirection::Any, FrameDirection::Rx, FrameDirection::Tx] {
                        ui.selectable_value(
                            &mut filter.direction,
                            direction,
                            direction_label(direction),
                        );
                    }
                })
                .response;
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "报文方向筛选")
            });
        }
        FrameColumn::Dlc => render_filter_text_input(
            ui,
            &mut filter.dlc_text,
            "DLC筛选",
            input_width,
            "frame-dlc-filter",
        ),
        FrameColumn::Data => render_filter_text_input(
            ui,
            &mut filter.data_hex,
            "数据筛选",
            input_width,
            "frame-data-filter",
        ),
        FrameColumn::Signals => {
            ui.add_space(input_width);
        }
    }
}

fn render_filter_text_input(
    ui: &mut Ui,
    value: &mut String,
    label: &'static str,
    width: f32,
    id: &'static str,
) {
    let palette = crate::theme::palette(ui.ctx());
    let response = ui.add_sized(
        Vec2::new(width, 22.0),
        egui::TextEdit::singleline(value)
            .id_salt(id)
            .font(mono_font(10.0, 400))
            .align(egui::Align2::LEFT_CENTER)
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(4, 0))
                    .stroke(egui::Stroke::NONE),
            ),
    );
    if response.hovered() || response.has_focus() {
        let color = if response.has_focus() {
            palette.accent.gamma_multiply(0.68)
        } else {
            palette.border.gamma_multiply(0.75)
        };
        ui.painter().rect_stroke(
            response.rect,
            egui::CornerRadius::same(3),
            egui::Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
    response.on_hover_text(label);
}

fn configure_filter_select(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let visuals = ui.visuals_mut();
    visuals.widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    visuals.widgets.hovered.bg_fill = palette.bg_tertiary.gamma_multiply(0.32);
    visuals.widgets.hovered.weak_bg_fill = palette.bg_tertiary.gamma_multiply(0.32);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, palette.border.gamma_multiply(0.75));
    visuals.widgets.active.bg_fill = palette.bg_primary;
    visuals.widgets.active.weak_bg_fill = palette.bg_primary;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, palette.accent.gamma_multiply(0.68));
    visuals.widgets.open.bg_fill = palette.bg_primary;
    visuals.widgets.open.weak_bg_fill = palette.bg_primary;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, palette.accent.gamma_multiply(0.68));
}

fn configure_filter_menu(ui: &mut Ui) {
    let spacing = ui.spacing_mut();
    spacing.item_spacing.y = 2.0;
    spacing.interact_size.y = 24.0;
    spacing.button_padding.y = 2.0;
}

fn short_frame_type_label(frame_type: FrameType) -> &'static str {
    match frame_type {
        FrameType::Any => "全部",
        FrameType::Can => "CAN",
        FrameType::CanFd => "FD",
        FrameType::Lin => "LIN",
        FrameType::Error => "错误",
    }
}

fn short_direction_label(direction: FrameDirection) -> &'static str {
    match direction {
        FrameDirection::Any => "全部",
        FrameDirection::Rx => "RX",
        FrameDirection::Tx => "TX",
    }
}

fn render_search_bar(ui: &mut Ui, state: &mut FrameTableState) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 3.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |bar| {
            let input_width = (bar.available_width() - 230.0).clamp(120.0, 320.0);
            let response = bar.add_sized(
                Vec2::new(input_width, 24.0),
                egui::TextEdit::singleline(&mut state.search).hint_text("查找报文"),
            );
            if state.search_focus_requested {
                response.request_focus();
                state.search_focus_requested = false;
            }
            if !state.search.trim().is_empty() {
                if state.search_matches.is_empty() {
                    bar.colored_label(palette.warning, "无结果");
                } else {
                    let current = state.search_result_index.map_or(0, |index| index + 1);
                    bar.label(format!(
                        "第 {current} 项，共 {} 项",
                        state.search_matches.len()
                    ));
                }
            }
            if crate::ui::components::icon_button_ghost_with_color(
                bar,
                Lucide::ChevronUp,
                12.0,
                palette.text_secondary,
                "上一个结果",
                palette.bg_tertiary,
                egui::Stroke::new(1.0, palette.border),
            )
            .clicked()
            {
                let count = state.search_matches.len();
                state.search_result_index = (count > 0).then(|| {
                    state
                        .search_result_index
                        .map_or(count - 1, |index| (index + count - 1) % count)
                });
            }
            if crate::ui::components::icon_button_ghost_with_color(
                bar,
                Lucide::ChevronDown,
                12.0,
                palette.text_secondary,
                "下一个结果",
                palette.bg_tertiary,
                egui::Stroke::new(1.0, palette.border),
            )
            .clicked()
            {
                let count = state.search_matches.len();
                state.search_result_index = (count > 0).then(|| {
                    state
                        .search_result_index
                        .map_or(0, |index| (index + 1) % count)
                });
            }
            bar.toggle_value(&mut state.search_case_sensitive, "Aa");
            bar.toggle_value(&mut state.search_whole_word, "ab");
            if crate::ui::components::icon_button_ghost_with_color(
                bar,
                Lucide::X,
                13.0,
                palette.text_secondary,
                "关闭搜索",
                palette.bg_tertiary,
                egui::Stroke::new(1.0, palette.border),
            )
            .clicked()
            {
                state.search_open = false;
            }
        },
    );
}

pub fn render(
    ui: &mut Ui,
    state: &mut FrameTableState,
    app_state: &mut AppState,
    log: &FrameLog,
    session: &SessionRuntime,
    revision: u64,
    start_time: Option<&str>,
) -> Vec<Event> {
    let palette = crate::theme::palette(ui.ctx());
    let mut events = Vec::new();
    state.filter.time_format = app_state.settings.frame.time_format;
    let initial_filter = state.filter.clone();
    let now = ui.input(|input| input.time);
    state.refresh_display_snapshot(log, now, app_state.settings.frame.monitor_refresh_rate);
    let display_log = state
        .display_snapshot
        .clone()
        .unwrap_or_else(|| Arc::new(log.clone()));
    let display_log = display_log.as_ref();
    if state.decoded_cache_revision != Some(revision) {
        state.decoded_cache.clear();
        state.expanded_rows.clear();
        state.decoded_cache_revision = Some(revision);
    }
    if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::F))
        && !ui.ctx().egui_wants_keyboard_input()
    {
        state.search_open = true;
        state.search_focus_requested = true;
    }
    if state.search_open && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        state.search_open = false;
    }
    render_toolbar(ui, state, app_state, display_log, now, revision);
    state.settings_window.render(
        ui.ctx(),
        &mut app_state.settings.frame,
        !session.dbc_resources().is_empty(),
    );
    if state.search_open {
        render_search_bar(ui, state);
    }
    if let Some(remaining) = state.update_debounced_filter(ui.input(|input| input.time)) {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(remaining));
    }
    let source_query = source_query_for_display(state, revision)
        .filter(|_| !session.playlist_entries().is_empty());
    let source_mode = source_query.is_some();
    if let Some(source_query) = source_query {
        if state.source_filter.as_ref() != Some(&source_query.filter)
            || state.source_revision != source_query.revision
        {
            state.prepare_source_query(source_query.revision, &source_query.filter);
        }
        if state.source_query_snapshot.is_none() {
            state.source_query_snapshot = source_query.snapshot;
        }
        state.load_requested_source_page(ui, session, &source_query.filter);
    } else {
        let paused_snapshot = state.paused_snapshot.take();
        let displayed_log = paused_snapshot.as_ref().unwrap_or(display_log);
        state.refresh(displayed_log, start_time);
        state.refresh_search(displayed_log);
        if app_state.settings.frame.highlight_changes && !state.table_paused {
            state.refresh_change_highlights(displayed_log, ui.input(|input| input.time));
        }
        state.paused_snapshot = paused_snapshot;
    }
    let paused_snapshot = state.paused_snapshot.take();
    let display_log = paused_snapshot.as_ref().unwrap_or(display_log);
    let total = if source_mode {
        state.source_total.unwrap_or(0)
    } else {
        state.matching_sequences.len() as u64
    };
    if let Some(result_index) = state.search_result_index
        && let Some(sequence) = state.search_matches.get(result_index).copied()
        && !source_mode
        && let Some(index) = state
            .matching_sequences
            .iter()
            .position(|candidate| *candidate == sequence)
    {
        state.selected_indices.clear();
        state.selected_indices.insert(index);
        state.selection_anchor = Some(index);
        state.selected_row = display_log.row(sequence).cloned();
        state.selected_previous_timestamp = sequence
            .checked_sub(1)
            .and_then(|previous| display_log.row(previous))
            .map(|previous| previous.frame.timestamp());
        state.selected_byte_index = None;
        state.scroll_to_index = Some(index);
    }
    let flattened_total =
        total as usize + state.expanded_rows.values().map(Vec::len).sum::<usize>();
    let auto_follow_active = should_auto_follow_latest(
        app_state.settings.frame.auto_scroll,
        app_state.session.playback.state,
        state.table_paused,
        source_mode,
    );
    let table_height = frame_table_body_height(ui);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), table_height),
        Layout::left_to_right(Align::Min),
        |content_area| {
            content_area.spacing_mut().item_spacing.x = 0.0;
            if state.show_properties {
                let available_width = content_area.available_width();
                let max_panel_width = (available_width - 124.0).max(0.0);
                let panel_width = state
                    .property_panel_width
                    .unwrap_or(280.0)
                    .clamp(200.0, 500.0)
                    .min(max_panel_width);
                content_area.allocate_ui_with_layout(
                    Vec2::new(panel_width, table_height),
                    Layout::top_down(Align::Min),
                    |panel_ui| render_properties_panel(panel_ui, state, session),
                );
                let (divider_rect, divider_response) = content_area
                    .allocate_exact_size(Vec2::new(4.0, table_height), egui::Sense::drag());
                content_area
                    .painter()
                    .rect_filled(divider_rect, 0.0, palette.border);
                let divider_response =
                    divider_response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if divider_response.drag_started() {
                    state.property_panel_width = Some(panel_width);
                }
                if divider_response.dragged() {
                    let current_width = state.property_panel_width.unwrap_or(panel_width);
                    state.property_panel_width = Some(
                        (current_width + divider_response.drag_delta().x)
                            .clamp(200.0, 500.0)
                            .min(max_panel_width),
                    );
                }
            }
            content_area.allocate_ui_with_layout(
                Vec2::new(content_area.available_width(), table_height),
                Layout::top_down(Align::Min),
                |table_area| {
                    egui::ScrollArea::horizontal()
                        .id_salt("frame-table-horizontal")
                        .auto_shrink([false, false])
                        .show(table_area, |ui| {
                            let settings = &mut app_state.settings.frame;
                            let columns = visible_frame_columns(
                                settings,
                                !session.dbc_resources().is_empty(),
                            );
                            let disclosure_column = columns
                                .iter()
                                .copied()
                                .find(|column| *column == FrameColumn::Time)
                                .or_else(|| columns.first().copied())
                                .unwrap_or(FrameColumn::Time);
                            let max_payload_len = if source_mode {
                                state.source_max_payload_len
                            } else {
                                state.matching_max_payload_len
                            };
                            let widths = effective_column_widths(
                                settings,
                                &columns,
                                ui.available_width(),
                                max_payload_len,
                            );
                            let total_width =
                                render_column_header(ui, state, settings, &columns, &widths);
                            if state.filter_bar_open {
                                render_filter_bar(
                                    ui,
                                    &mut state.filter,
                                    &columns,
                                    &widths,
                                    total_width,
                                );
                            }
                            ui.set_width(total_width);
                            let time_format = app_state.settings.frame.time_format;
                            let can_id_prefix = app_state.settings.frame.can_id_format == "0x";
                            let now = ui.input(|input| input.time);
                            let mut rows_scroll = egui::ScrollArea::vertical()
                                .id_salt("frame-table-rows")
                                .auto_shrink([false, false])
                                .stick_to_bottom(auto_follow_active);
                            if auto_follow_active {
                                rows_scroll = rows_scroll.vertical_scroll_offset(
                                    state.auto_follow_offset.unwrap_or(0.0),
                                );
                            } else if let Some(index) = state.scroll_to_index {
                                rows_scroll = rows_scroll.vertical_scroll_offset(
                                    flattened_index(index, &state.expanded_rows) as f32
                                        * ROW_HEIGHT,
                                );
                            }
                            let body = rows_scroll.show_rows(
                                ui,
                                ROW_HEIGHT,
                                flattened_total,
                                |ui, row_range| {
                                    for flat_index in row_range {
                                        let Some(table_row) =
                                            flattened_row(flat_index, &state.expanded_rows)
                                        else {
                                            continue;
                                        };
                                        let index = match table_row {
                                            FlattenedRow::Signal(parent_index, signal_index) => {
                                                if let Some(signals) =
                                                    state.expanded_rows.get(&parent_index)
                                                    && let Some(signal) = signals.get(signal_index)
                                                {
                                                    render_signal_subrow(
                                                        ui,
                                                        total_width,
                                                        signal,
                                                    );
                                                }
                                                continue;
                                            }
                                            FlattenedRow::Frame(index) => index,
                                        };
                                        let (row, previous_timestamp, previous_frame, sequence) =
                                            if source_mode {
                                                let page_offset = (index / SOURCE_PAGE_SIZE
                                                    * SOURCE_PAGE_SIZE)
                                                    as u64;
                                                if state
                                                    .source_page
                                                    .as_ref()
                                                    .is_none_or(|page| page.offset != page_offset)
                                                {
                                                    state.request_source_page(page_offset);
                                                    ui.ctx().request_repaint();
                                                    continue;
                                                }
                                                let Some(page) = state.source_page.as_ref() else {
                                                    continue;
                                                };
                                                let local_index = index as u64 - page.offset;
                                                let Some(row) =
                                                    page.rows.get(local_index as usize).cloned()
                                                else {
                                                    continue;
                                                };
                                                let previous_row = if local_index > 0 {
                                                    page.rows
                                                        .get(local_index as usize - 1)
                                                        .map(|row| &row.frame)
                                                } else {
                                                    page.previous_frame.as_ref()
                                                };
                                                (
                                                    row,
                                                    previous_row.map(|frame| frame.timestamp()),
                                                    previous_row.cloned(),
                                                    None,
                                                )
                                            } else {
                                                let Some(sequence) =
                                                    state.matching_sequences.get(index).copied()
                                                else {
                                                    continue;
                                                };
                                                let Some(row) = display_log.row(sequence).cloned()
                                                else {
                                                    continue;
                                                };
                                                let previous_row = sequence
                                                    .checked_sub(1)
                                                    .and_then(|previous| display_log.row(previous))
                                                    .filter(|previous| {
                                                        previous.frame.same_identity(&row.frame)
                                                    });
                                                (
                                                    row,
                                                    previous_row
                                                        .map(|previous| previous.frame.timestamp()),
                                                    previous_row
                                                        .map(|previous| previous.frame.clone()),
                                                    Some(sequence),
                                                )
                                            };
                                        let mask = if source_mode
                                            && app_state.settings.frame.highlight_changes
                                        {
                                            previous_frame
                                                .as_ref()
                                                .map(|previous| {
                                                    changed_trace_byte_mask(&row.frame, previous)
                                                })
                                                .unwrap_or_default()
                                        } else if app_state.settings.frame.highlight_changes {
                                            sequence
                                                .and_then(|sequence| {
                                                    state.changed_by_sequence.get(&sequence)
                                                })
                                                .map(|(mask, _)| *mask)
                                                .unwrap_or_default()
                                        } else {
                                            0
                                        };
                                        let recently_changed = sequence
                                            .and_then(|sequence| {
                                                state.changed_by_sequence.get(&sequence)
                                            })
                                            .is_some_and(|(_, changed_at)| now - changed_at < 0.8);
                                        let highlight_active = should_highlight_changed_bytes(
                                            source_mode,
                                            state.table_paused,
                                            recently_changed,
                                            sequence.is_some_and(|sequence| {
                                                state.paused_highlight_sequences.contains(&sequence)
                                            }),
                                        );
                                        let animate_highlight =
                                            !source_mode && !state.table_paused && recently_changed;
                                        if animate_highlight {
                                            ui.ctx()
                                                .request_repaint_after(Duration::from_millis(100));
                                        }
                                        let selected = state.selected_indices.contains(&index);
                                        let row_rect = egui::Rect::from_min_size(
                                            ui.cursor().min,
                                            egui::vec2(total_width, ROW_HEIGHT),
                                        );
                                        if selected {
                                            ui.painter().rect_filled(
                                                row_rect,
                                                0.0,
                                                ui.visuals().selection.bg_fill,
                                            );
                                        }
                                        let response = ui.interact(
                                            row_rect,
                                            egui::Id::unique((
                                                "frame-row",
                                                source_mode,
                                                revision,
                                                index,
                                            )),
                                            egui::Sense::click(),
                                        );
                                        if state.scroll_to_index == Some(index) {
                                            response.scroll_to_me(Some(egui::Align::Center));
                                            state.scroll_to_index = None;
                                        }
                                        let mut mark_clicked = false;
                                        let mut expand_clicked = false;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            let marked = state.marked_indices.contains(&index);
                                            let mark_rect = egui::Rect::from_min_size(
                                                ui.cursor().min,
                                                Vec2::new(UTILITY_COLUMN_WIDTH, ROW_HEIGHT),
                                            );
                                            let hovered = ui.ctx().input(|input| {
                                                input
                                                    .pointer
                                                    .hover_pos()
                                                    .is_some_and(|pos| mark_rect.contains(pos))
                                            });
                                            let label =
                                                if marked { "取消标记" } else { "标记" };
                                            let mark_response = ui
                                                .add_sized(
                                                    Vec2::new(UTILITY_COLUMN_WIDTH, ROW_HEIGHT),
                                                    egui::Button::image(frame_mark_star_image(
                                                        if marked || hovered {
                                                            palette.accent
                                                        } else {
                                                            color_with_alpha(
                                                                palette.text_muted,
                                                                0.55,
                                                            )
                                                        },
                                                        marked,
                                                    ))
                                                    .frame(false)
                                                    .min_size(Vec2::ZERO),
                                                )
                                                .on_hover_text(label);
                                            mark_response.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::Button,
                                                    true,
                                                    label,
                                                )
                                            });
                                            if mark_response.clicked() {
                                                if !state.marked_indices.remove(&index) {
                                                    state.marked_indices.insert(index);
                                                }
                                                mark_clicked = true;
                                            }
                                            for column in &columns {
                                                let width = widths[column_index(*column)];
                                                let text = match column {
                                                    FrameColumn::Time => format_frame_time(
                                                        row.frame.timestamp(),
                                                        previous_timestamp,
                                                        row.time_origin,
                                                        time_format,
                                                        row.start_time.as_deref().or(start_time),
                                                    ),
                                                    FrameColumn::Channel => {
                                                        row.frame.channel_label()
                                                    }
                                                    FrameColumn::CanId => format!(
                                                        "{}{:0width$X}",
                                                        if can_id_prefix { "0x" } else { "" },
                                                        row.frame.identifier(),
                                                        width = if row.frame.is_extended() {
                                                            if row.frame.can_frame().is_some() { 8 } else { 2 }
                                                        } else { 3 }
                                                    ),
                                                    FrameColumn::Name => row
                                                        .message_name
                                                        .as_deref()
                                                        .unwrap_or("无")
                                                        .to_string(),
                                                    FrameColumn::Type => {
                                                        row.frame.type_label().to_string()
                                                    }
                                                    FrameColumn::Direction => {
                                                        if row.frame.is_tx() { "TX" } else { "RX" }
                                                            .into()
                                                    }
                                                    FrameColumn::Dlc => row.frame.length().to_string(),
                                                    FrameColumn::Data => String::new(),
                                                    FrameColumn::Signals => String::new(),
                                                };
                                                if *column == FrameColumn::Data {
                                                    render_data_cell(
                                                        ui,
                                                        &row.frame,
                                                        width,
                                                        mask,
                                                        highlight_active,
                                                        animate_highlight,
                                                        now,
                                                    );
                                                } else                                                 if *column == disclosure_column {
                                                    let expanded =
                                                        state.expanded_rows.contains_key(&index);
                                                    expand_clicked = render_disclosure_cell(
                                                        ui,
                                                        width,
                                                        text,
                                                        row.message_name.is_some(),
                                                        expanded,
                                                    );
                                                    if expand_clicked {
                                                        if expanded {
                                                            state.expanded_rows.remove(&index);
                                                        } else if let Err(error) =
                                                            toggle_expanded_signals(
                                                                state,
                                                                session,
                                                                index,
                                                                sequence.unwrap_or(
                                                                    row.frame.timestamp().to_bits(),
                                                                ),
                                                                &row,
                                                            )
                                                        {
                                                            tracing::warn!(
                                                                error = %error,
                                                                "failed to expand decoded frame signals"
                                                            );
                                                        }
                                                    }
                                                } else {
                                                    match column {
                                                        FrameColumn::Type => {
                                                            let (foreground, background) =
                                                                frame_type_badge_colors(
                                                                    &row.frame,
                                                                    palette,
                                                                );
                                                            render_badge_cell(
                                                                ui, width, &text, foreground,
                                                                background,
                                                            );
                                                        }
                                                        FrameColumn::Direction => {
                                                            let (foreground, alpha) =
                                                                if row.frame.is_tx() {
                                                                    (palette.accent, 0.14)
                                                                } else {
                                                                    (palette.text_secondary, 0.10)
                                                                };
                                                            render_badge_cell(
                                                                ui,
                                                                width,
                                                                &text,
                                                                foreground,
                                                                color_with_alpha(foreground, alpha),
                                                            );
                                                        }
                                                        _ => {
                                                            let (font, color) = match column {
                                                                FrameColumn::Time => (
                                                                    mono_font(11.0, 400),
                                                                    palette.text_primary,
                                                                ),
                                                                FrameColumn::Channel => (
                                                                    mono_font(10.5, 400),
                                                                    palette.text_secondary,
                                                                ),
                                                                FrameColumn::CanId => (
                                                                    mono_font(11.0, 500),
                                                                    palette.text_primary,
                                                                ),
                                                                FrameColumn::Name => (
                                                                    sans_font(11.0, 400),
                                                                    palette.text_primary,
                                                                ),
                                                                FrameColumn::Dlc => (
                                                                    mono_font(11.0, 400),
                                                                    palette.text_primary,
                                                                ),
                                                                _ => (
                                                                    sans_font(11.0, 400),
                                                                    palette.text_primary,
                                                                ),
                                                            };
                                                            render_text_cell(
                                                                ui, width, text, font, color,
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        });
                                        if response.clicked() && !mark_clicked && !expand_clicked {
                                            select_row(
                                                state,
                                                index,
                                                ui.input(|input| input.modifiers),
                                                total,
                                            );
                                            state.selected_row = Some(row.clone());
                                            state.selected_previous_timestamp = previous_timestamp;
                                            state.selected_byte_index = None;
                                            state.scroll_to_index = None;
                                        }
                                        if response.secondary_clicked() {
                                            state.selected_indices.clear();
                                            state.selected_indices.insert(index);
                                            state.selection_anchor = Some(index);
                                            state.selected_row = Some(row.clone());
                                            state.selected_previous_timestamp = previous_timestamp;
                                            state.selected_byte_index = None;
                                        }
                                        let painter = ui.painter();
                                        let mut divider_x = row_rect.left() + UTILITY_COLUMN_WIDTH;
                                        painter.line_segment(
                                            [
                                                egui::pos2(divider_x, row_rect.top()),
                                                egui::pos2(divider_x, row_rect.bottom()),
                                            ],
                                            egui::Stroke::new(
                                                1.0,
                                                palette.border.gamma_multiply(0.3),
                                            ),
                                        );
                                        for (index, column) in columns.iter().enumerate() {
                                            divider_x += widths[column_index(*column)];
                                            if index + 1 < columns.len() {
                                                painter.line_segment(
                                                    [
                                                        egui::pos2(divider_x, row_rect.top()),
                                                        egui::pos2(divider_x, row_rect.bottom()),
                                                    ],
                                                    egui::Stroke::new(
                                                        1.0,
                                                        palette.border.gamma_multiply(0.3),
                                                    ),
                                                );
                                            }
                                        }
                                        painter.line_segment(
                                            [
                                                egui::pos2(row_rect.left(), row_rect.bottom()),
                                                egui::pos2(row_rect.right(), row_rect.bottom()),
                                            ],
                                            egui::Stroke::new(
                                                1.0,
                                                palette.border.gamma_multiply(0.6),
                                            ),
                                        );
                                        response.context_menu(|ui| {
                                            state.selected_row = Some(row.clone());
                                            state.selected_previous_timestamp = previous_timestamp;
                                            state.selected_byte_index = None;
                                            if ui.button("复制行").clicked() {
                                                ui.ctx().copy_text(copy_row(
                                                    &row,
                                                    previous_timestamp,
                                                    time_format,
                                                    start_time,
                                                ));
                                                ui.close();
                                            }
                                            if ui.button("复制 ID").clicked() {
                                                ui.ctx().copy_text(format!(
                                                    "{}{:X}",
                                                    if can_id_prefix { "0x" } else { "" },
                                                    row.frame.identifier()
                                                ));
                                                ui.close();
                                            }
                                            if ui.button("复制 Hex").clicked() {
                                                ui.ctx().copy_text(payload_hex(&row.frame));
                                                ui.close();
                                            }
                                            if ui.button("复制 Binary").clicked() {
                                                ui.ctx().copy_text(payload_binary(&row.frame));
                                                ui.close();
                                            }
                                            if ui.button("复制信号值").clicked() {
                                                let decoded = decode_cached(
                                                    state,
                                                    session,
                                                    sequence
                                                        .unwrap_or(row.frame.timestamp().to_bits()),
                                                    &row,
                                                );
                                                let copied = decoded.map_or_else(
                                                    |error| format!("DBC 解码失败: {error}"),
                                                    |signals| {
                                                        signals
                                                            .iter()
                                                            .map(|signal| {
                                                                format!(
                                                                    "{}={:.6} {}",
                                                                    signal.name,
                                                                    signal.physical_value,
                                                                    signal.unit
                                                                )
                                                            })
                                                            .collect::<Vec<_>>()
                                                            .join("\n")
                                                    },
                                                );
                                                ui.ctx().copy_text(copied);
                                                ui.close();
                                            }
                                            if ui.button("添加到曲线").clicked() {
                                                app_state
                                                    .apply(Command::OpenPanel(PanelKind::Chart));
                                                let mut signals = app_state
                                                    .chart
                                                    .as_ref()
                                                    .map(|chart| chart.signals.clone())
                                                    .unwrap_or_default();
                                                if let Some(frame) = row.frame.can_frame() {
                                                    for signal in session.dbc_signals(frame.bus_id) {
                                                        if signal.key.can_id == frame.can_id
                                                            && signal.key.is_extended
                                                                == frame.is_extended
                                                            && !signals.iter().any(|current| {
                                                                current.key == signal.key
                                                            })
                                                        {
                                                            signals.push(signal);
                                                        }
                                                    }
                                                }
                                                if !signals.is_empty() {
                                                    events.push(
                                                        app_state.apply(Command::SetChartSignals(
                                                            signals,
                                                        )),
                                                    );
                                                }
                                                ui.close();
                                            }
                                            if ui.button("按此 ID 过滤").clicked() {
                                                state.filter.can_id =
                                                    format!("0x{:X}", row.frame.identifier());
                                                state.filter.channel = None;
                                                state.filter.channel_text = row.frame.channel_label();
                                                ui.close();
                                            }
                                            if ui.button("查看报文属性").clicked() {
                                                state.selected_row = Some(row.clone());
                                                state.selected_previous_timestamp =
                                                    previous_timestamp;
                                                state.selected_byte_index = None;
                                                state.show_properties = true;
                                                ui.close();
                                            }
                                        });
                                    }
                                },
                            );
                            state.auto_follow_offset =
                                Some((body.content_size.y - body.inner_rect.height()).max(0.0));
                            if total == 0 {
                                let icon_rect = egui::Rect::from_center_size(
                                    body.inner_rect.center(),
                                    Vec2::splat(40.0),
                                );
                                ui.put(
                                    icon_rect,
                                    Lucide::Activity
                                        .size(40.0)
                                        .color(palette.text_secondary.gamma_multiply(0.3))
                                        .stroke_width(1.2),
                                );
                            }
                            if state.scroll_to_index.is_some() {
                                state.scroll_to_index = None;
                            }
                        });
                },
            );
        },
    );
    render_statusbar(
        ui,
        state,
        app_state,
        session,
        display_log,
        source_mode,
        total,
        display_log.len(),
    );
    state.paused_snapshot = paused_snapshot;
    if state.filter != initial_filter {
        events.push(app_state.apply(Command::SetFrameFilter(state.filter.clone())));
    }
    events
}

enum FlattenedRow {
    Frame(usize),
    Signal(usize, usize),
}

fn flattened_index(
    frame_index: usize,
    expanded: &BTreeMap<usize, Vec<canscope_app_core::DecodedSignal>>,
) -> usize {
    frame_index
        + expanded
            .range(..frame_index)
            .map(|(_, signals)| signals.len())
            .sum::<usize>()
}

fn flattened_row(
    flat_index: usize,
    expanded: &BTreeMap<usize, Vec<canscope_app_core::DecodedSignal>>,
) -> Option<FlattenedRow> {
    let mut inserted = 0;
    for (parent_index, signals) in expanded {
        let parent_flat = parent_index + inserted;
        if flat_index == parent_flat {
            return Some(FlattenedRow::Frame(*parent_index));
        }
        if flat_index < parent_flat {
            return flat_index.checked_sub(inserted).map(FlattenedRow::Frame);
        }
        if flat_index > parent_flat && flat_index <= parent_flat + signals.len() {
            return Some(FlattenedRow::Signal(
                *parent_index,
                flat_index - parent_flat - 1,
            ));
        }
        inserted += signals.len();
    }
    flat_index.checked_sub(inserted).map(FlattenedRow::Frame)
}

fn render_signal_subrow(ui: &mut Ui, total_width: f32, signal: &canscope_app_core::DecodedSignal) {
    let palette = crate::theme::palette(ui.ctx());
    let row_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(total_width, ROW_HEIGHT));
    ui.painter()
        .rect_filled(row_rect, 0.0, ui.visuals().widgets.noninteractive.bg_fill);
    ui.allocate_ui_with_layout(
        Vec2::new(total_width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |row_ui| {
            row_ui.add_space(UTILITY_COLUMN_WIDTH + 22.0);
            row_ui.label(
                egui::RichText::new(&signal.name)
                    .font(sans_font(11.0, 400))
                    .color(palette.text_primary),
            );
            row_ui.label(
                egui::RichText::new("=")
                    .font(mono_font(10.5, 400))
                    .color(palette.text_muted),
            );
            row_ui.label(
                egui::RichText::new(format!("{:.6}", signal.physical_value))
                    .font(mono_font(10.5, 400))
                    .color(palette.accent),
            );
            if !signal.unit.is_empty() {
                row_ui.label(
                    egui::RichText::new(&signal.unit)
                        .font(sans_font(11.0, 400))
                        .color(palette.text_secondary),
                );
            }
            if let Some(label) = signal.label.as_deref() {
                row_ui.label(
                    egui::RichText::new(format!("({label})"))
                        .font(sans_font(11.0, 400))
                        .color(palette.text_secondary),
                );
            }
            if let Some(comment) = signal.comment.as_deref() {
                row_ui.label(
                    egui::RichText::new(format!("· {comment}"))
                        .font(sans_font(11.0, 400))
                        .color(palette.text_muted),
                );
            }
        },
    );
}

fn render_disclosure_cell(
    ui: &mut Ui,
    width: f32,
    text: String,
    can_expand: bool,
    expanded: bool,
) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        Vec2::new(width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |cell_ui| {
            if can_expand {
                let icon = if expanded {
                    Lucide::ChevronDown
                } else {
                    Lucide::ChevronRight
                };
                let button = egui::Button::image(
                    crate::ui::components::icon_with_color(icon, 12.0, palette.text_secondary)
                        .image(),
                )
                .frame(false)
                .min_size(Vec2::ZERO);
                let label = if expanded {
                    "收起信号"
                } else {
                    "展开信号"
                };
                let response = cell_ui
                    .add_sized(Vec2::new(16.0, ROW_HEIGHT), button)
                    .on_hover_text(label);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                clicked = response.clicked();
            } else {
                cell_ui.allocate_exact_size(Vec2::new(16.0, ROW_HEIGHT), Sense::hover());
            }
            cell_ui.add_space(2.0);
            cell_ui.add_sized(
                Vec2::new((width - 28.0).max(0.0), ROW_HEIGHT),
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(mono_font(11.0, 400))
                        .color(palette.text_primary),
                )
                .truncate()
                .selectable(false),
            );
            cell_ui.add_space(10.0);
        },
    );
    clicked
}

fn column_index(column: FrameColumn) -> usize {
    match column {
        FrameColumn::Time => 0,
        FrameColumn::Channel => 1,
        FrameColumn::CanId => 2,
        FrameColumn::Name => 3,
        FrameColumn::Type => 4,
        FrameColumn::Direction => 5,
        FrameColumn::Dlc => 6,
        FrameColumn::Data => 7,
        FrameColumn::Signals => 8,
    }
}

fn column_label(column: FrameColumn) -> &'static str {
    match column {
        FrameColumn::Time => "时间",
        FrameColumn::Channel => "通道",
        FrameColumn::CanId => "CAN ID",
        FrameColumn::Name => "名称",
        FrameColumn::Type => "类型",
        FrameColumn::Direction => "方向",
        FrameColumn::Dlc => "DLC",
        FrameColumn::Data => "数据",
        FrameColumn::Signals => "信号值",
    }
}

fn frame_mark_star_svg(color: egui::Color32, marked: bool) -> String {
    let icon = crate::ui::components::icon_with_color(Lucide::Star, 13.0, color);
    if marked {
        let fill = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
        icon.svg()
            .replacen("fill=\"none\"", &format!("fill=\"{fill}\""), 1)
    } else {
        icon.svg()
    }
}

fn frame_mark_star_image(color: egui::Color32, marked: bool) -> egui::Image<'static> {
    if !marked {
        return crate::ui::components::icon_with_color(Lucide::Star, 13.0, color).image();
    }

    let svg = frame_mark_star_svg(color, true);
    egui::Image::from_bytes(
        format!(
            "bytes://canscope/frame-table/star-filled-{:02x}{:02x}{:02x}.svg",
            color.r(),
            color.g(),
            color.b()
        ),
        svg.into_bytes(),
    )
    .fit_to_exact_size(Vec2::splat(13.0))
    .alt_text("star")
    .show_loading_spinner(false)
}

fn cache_estimate_job(cache_mb: f64, color: egui::Color32) -> egui::text::LayoutJob {
    // One TextFormat (and thus one font face) keeps the CJK label and the
    // Latin value on the same baseline. Mixing sans/mono sections makes
    // epaint place each section on its own baseline, which visually drops
    // 「缓存估算」 below the value text.
    let format = egui::TextFormat::simple(cjk_font(11.0, 400), color);
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("缓存估算: {cache_mb:.1} MB"), 0.0, format);
    job
}

fn render_statusbar(
    ui: &mut Ui,
    state: &FrameTableState,
    app_state: &AppState,
    session: &SessionRuntime,
    display_log: &FrameLog,
    source_mode: bool,
    total: u64,
    display_total: usize,
) -> egui::Rect {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), STATUSBAR_HEIGHT),
        Sense::hover(),
    );
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 0.0))),
        |status| {
            status.horizontal_centered(|status| {
                status.spacing_mut().item_spacing.x = 12.0;
                if state.table_paused {
                    status.label(
                        egui::RichText::new("已暂停")
                            .font(cjk_font(11.0, 400))
                            .color(palette.accent),
                    );
                }
                if source_mode && state.table_paused {
                    status.label(
                        egui::RichText::new("已冻结当前源过滤结果；筛选变更在继续后生效")
                            .font(cjk_font(11.0, 400))
                            .color(palette.accent),
                    );
                }
                if let Some(error) = &state.source_error {
                    status.label(
                        egui::RichText::new(format!("源查询失败：{error}"))
                            .font(cjk_font(11.0, 400))
                            .color(palette.error),
                    );
                } else if source_mode && state.requested_source_page.is_some() {
                    status.label(
                        egui::RichText::new("正在查询源报文…")
                            .font(cjk_font(11.0, 400))
                            .color(palette.text_secondary),
                    );
                } else if total == 0 && !source_mode {
                    match &app_state.session.load {
                        LoadState::Indexing { indexed_frames } => {
                            status.label(
                                egui::RichText::new(format!("正在索引：{indexed_frames} 帧"))
                                    .font(cjk_font(11.0, 400))
                                    .color(palette.text_secondary),
                            );
                        }
                        LoadState::Error { message } => {
                            status.label(
                                egui::RichText::new(message)
                                    .font(cjk_font(11.0, 400))
                                    .color(palette.error),
                            );
                        }
                        _ => {}
                    }
                }
                if state.search_open && !state.search.trim().is_empty() && !source_mode {
                    let current = state.search_result_index.map_or(0, |index| index + 1);
                    status.label(
                        egui::RichText::new(format!(
                            "查找 {current}/{}",
                            state.search_matches.len()
                        ))
                        .font(cjk_font(11.0, 400))
                        .color(palette.text_secondary),
                    );
                }
                status.with_layout(Layout::right_to_left(Align::Center), |status| {
                    status.spacing_mut().item_spacing.x = 12.0;
                    let (received, transmitted, errors) = display_log.monitor_counts();
                    let chart_cache_bytes = session.store.read().session_info();
                    let cache_bytes = display_log
                        .estimated_memory_bytes()
                        .saturating_add(chart_cache_bytes.raw_bytes)
                        .saturating_add(chart_cache_bytes.lod_bytes);
                    let cache_mb = cache_bytes as f64 / (1024.0 * 1024.0);
                    status
                        .label(
                            egui::RichText::new(if source_mode {
                                format!("{total} 条源查询结果")
                            } else {
                                format!("{total} / {display_total}")
                            })
                            .font(cjk_font(11.0, 400))
                            .color(palette.text_secondary),
                        )
                        .on_hover_text("当前表格结果数 / 当前缓存报文数");
                    status
                        .label(
                            egui::RichText::new(format!("Err: {errors}"))
                                .font(cjk_font(11.0, 400))
                                .color(if errors > 0 {
                                    palette.error.gamma_multiply(0.7)
                                } else {
                                    palette.text_secondary
                                }),
                        )
                        .on_hover_text("当前报文缓存中的错误帧");
                    status
                        .label(
                            egui::RichText::new(format!("TX: {transmitted}"))
                                .font(cjk_font(11.0, 400))
                                .color(palette.text_secondary),
                        )
                        .on_hover_text("当前报文缓存中的发送帧");
                    status
                        .label(
                            egui::RichText::new(format!("RX: {received}"))
                                .font(cjk_font(11.0, 400))
                                .color(palette.text_secondary),
                        )
                        .on_hover_text("当前报文缓存中的接收帧");
                    status
                        .label(cache_estimate_job(cache_mb, palette.text_secondary))
                        .on_hover_text("报文缓存与曲线缓存的近似内存占用");
                });
            });
        },
    );
    rect
}

fn frame_table_body_height(ui: &Ui) -> f32 {
    (ui.available_height() - STATUSBAR_HEIGHT - ui.spacing().item_spacing.y).max(0.0)
}

fn visible_frame_columns(
    settings: &canscope_app_core::FrameSettings,
    has_dbc: bool,
) -> Vec<FrameColumn> {
    if settings.visible_columns.is_empty() {
        return vec![FrameColumn::Time];
    }
    let columns = settings
        .visible_columns
        .iter()
        .copied()
        .filter(|column| {
            *column != FrameColumn::Signals && (has_dbc || *column != FrameColumn::Name)
        })
        .collect::<Vec<_>>();
    if columns.is_empty() {
        canscope_app_core::FrameSettings::default()
            .visible_columns
            .into_iter()
            .filter(|column| has_dbc || *column != FrameColumn::Name)
            .collect()
    } else {
        columns
    }
}

fn column_min_width(column: FrameColumn) -> f32 {
    match column {
        FrameColumn::Time => 60.0,
        FrameColumn::Channel => 40.0,
        FrameColumn::CanId => 50.0,
        FrameColumn::Name => 60.0,
        FrameColumn::Type => 40.0,
        FrameColumn::Direction => 36.0,
        FrameColumn::Dlc => 36.0,
        FrameColumn::Data | FrameColumn::Signals => 80.0,
    }
}

fn column_max_width(column: FrameColumn) -> f32 {
    if column == FrameColumn::Data {
        canscope_app_core::FRAME_DATA_COLUMN_MAX_WIDTH
    } else {
        600.0
    }
}

fn effective_column_widths(
    settings: &canscope_app_core::FrameSettings,
    columns: &[FrameColumn],
    available_width: f32,
    max_payload_len: usize,
) -> Vec<f32> {
    let defaults = canscope_app_core::FrameSettings::default().column_widths;
    let mut widths = settings.column_widths.clone();
    widths.resize(defaults.len(), 100.0);
    for column in columns {
        let index = column_index(*column);
        widths[index] = widths[index].clamp(column_min_width(*column), column_max_width(*column));
    }
    if columns.contains(&FrameColumn::Data) {
        let data_index = column_index(FrameColumn::Data);
        let fixed_width: f32 = columns
            .iter()
            .filter(|column| **column != FrameColumn::Data)
            .map(|column| widths[column_index(*column)])
            .sum();
        widths[data_index] = widths[data_index]
            .max(available_width - UTILITY_COLUMN_WIDTH - fixed_width)
            .max(data_payload_content_width(max_payload_len))
            .max(column_min_width(FrameColumn::Data));
    }
    widths
}

fn data_payload_content_width(payload_len: usize) -> f32 {
    DATA_CELL_LEFT_PADDING + payload_len.min(64) as f32 * DATA_BYTE_WIDTH + DATA_CELL_RIGHT_PADDING
}

fn render_column_header(
    ui: &mut Ui,
    state: &mut FrameTableState,
    settings: &mut canscope_app_core::FrameSettings,
    columns: &[FrameColumn],
    widths: &[f32],
) -> f32 {
    let palette = crate::theme::palette(ui.ctx());
    let defaults = canscope_app_core::FrameSettings::default().column_widths;
    if settings.column_widths.len() < defaults.len() {
        settings.column_widths.resize(defaults.len(), 100.0);
    }
    if settings.visible_columns.is_empty() {
        settings.visible_columns.push(FrameColumn::Time);
    }
    settings
        .visible_columns
        .retain(|column| settings.column_widths.get(column_index(*column)).is_some());
    let total_width = UTILITY_COLUMN_WIDTH
        + columns
            .iter()
            .map(|column| widths[column_index(*column)])
            .sum::<f32>();
    let (table_header, _) = ui.allocate_exact_size(Vec2::new(total_width, 32.0), Sense::hover());
    ui.painter()
        .rect_filled(table_header, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [table_header.left_bottom(), table_header.right_bottom()],
        egui::Stroke::new(2.0, palette.border),
    );
    let filter_toggle_rect = egui::Rect::from_center_size(
        egui::pos2(
            table_header.left() + UTILITY_COLUMN_WIDTH * 0.5,
            table_header.center().y,
        ),
        Vec2::splat(18.0),
    );
    let filter_toggle = ui.put(
        filter_toggle_rect,
        egui::Button::image(
            crate::ui::components::icon(
                ui,
                if state.filter_bar_open {
                    Lucide::ChevronDown
                } else {
                    Lucide::ChevronRight
                },
                11.0,
            )
            .image(),
        )
        .frame(false)
        .min_size(Vec2::splat(18.0)),
    );
    let filter_toggle_label = if state.filter_bar_open {
        "关闭筛选"
    } else {
        "打开筛选"
    };
    filter_toggle
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, filter_toggle_label));
    let filter_toggle = filter_toggle.on_hover_text(filter_toggle_label);
    if filter_toggle.clicked() {
        state.filter_bar_open = !state.filter_bar_open;
    }
    ui.painter().line_segment(
        [
            egui::pos2(
                table_header.left() + UTILITY_COLUMN_WIDTH,
                table_header.top(),
            ),
            egui::pos2(
                table_header.left() + UTILITY_COLUMN_WIDTH,
                table_header.bottom(),
            ),
        ],
        egui::Stroke::new(1.0, palette.border),
    );
    let mut x = table_header.left() + UTILITY_COLUMN_WIDTH;
    for column in columns {
        let index = column_index(*column);
        let width = widths[index];
        let cell = egui::Rect::from_min_size(
            egui::pos2(x, table_header.top()),
            Vec2::new(width, table_header.height()),
        );
        ui.painter().text(
            cell.left_center() + egui::vec2(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            column_label(*column),
            sans_font(11.0, 600),
            palette.text_secondary,
        );
        ui.painter().line_segment(
            [cell.right_top(), cell.right_bottom()],
            egui::Stroke::new(1.0, palette.border),
        );
        let resize_rect = egui::Rect::from_center_size(
            egui::pos2(cell.right(), cell.center().y),
            egui::vec2(8.0, cell.height()),
        );
        let resize = ui.interact(
            resize_rect,
            egui::Id::unique(("frame-column-resize", index)),
            Sense::drag(),
        );
        if resize.drag_started() {
            state.resizing_column = Some(index);
        }
        if resize.dragged() {
            if let Some(resizing_index) = state.resizing_column
                && resizing_index == index
                && resize.drag_delta().x != 0.0
            {
                if *column == FrameColumn::Data && settings.column_widths[index] == defaults[index]
                {
                    settings.column_widths[index] = width;
                }
                settings.column_widths[index] = (settings.column_widths[index]
                    + resize.drag_delta().x)
                    .clamp(column_min_width(*column), column_max_width(*column));
            }
        }
        if resize.drag_stopped() {
            state.resizing_column = None;
        }
        if resize.hovered() || resize.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        x += width;
    }
    total_width
}

fn color_with_alpha(color: egui::Color32, alpha: f32) -> egui::Color32 {
    color.gamma_multiply(alpha.clamp(0.0, 1.0))
}

fn frame_type_badge_colors(
    frame: &canscope_core::TraceRecord,
    palette: &crate::theme::Palette,
) -> (egui::Color32, egui::Color32) {
    let (foreground, alpha) = match frame {
        canscope_core::TraceRecord::Can(frame) if frame.is_error => (palette.error, 0.18),
        canscope_core::TraceRecord::Can(frame) if frame.is_fd => (palette.accent, 0.18),
        canscope_core::TraceRecord::Can(_) => (palette.success, 0.16),
        canscope_core::TraceRecord::Lin(_) => (palette.text_secondary, 0.12),
    };
    (foreground, color_with_alpha(foreground, alpha))
}

fn render_text_cell(
    ui: &mut Ui,
    width: f32,
    text: String,
    font: egui::FontId,
    color: egui::Color32,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |cell_ui| {
            cell_ui.add_space(10.0);
            cell_ui.add_sized(
                Vec2::new((width - 20.0).max(0.0), ROW_HEIGHT),
                egui::Label::new(egui::RichText::new(text).font(font).color(color))
                    .truncate()
                    .selectable(false),
            );
            cell_ui.add_space(10.0);
        },
    );
}

fn render_badge_cell(
    ui: &mut Ui,
    width: f32,
    text: &str,
    foreground: egui::Color32,
    background: egui::Color32,
) {
    let (cell_rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    let font = mono_font(10.0, 600);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, foreground);
    let badge_width = (galley.size().x + 10.0).min((width - 20.0).max(0.0));
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(cell_rect.left() + 10.0, cell_rect.center().y - 8.0),
        Vec2::new(badge_width, 16.0),
    );
    let painter = ui
        .painter()
        .with_clip_rect(cell_rect.shrink2(Vec2::new(10.0, 0.0)));
    painter.rect_filled(badge_rect, 2.0, background);
    painter.galley(
        egui::pos2(
            badge_rect.left() + 5.0,
            badge_rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        foreground,
    );
}

fn should_highlight_changed_bytes(
    source_mode: bool,
    table_paused: bool,
    recently_changed: bool,
    highlighted_at_pause: bool,
) -> bool {
    !source_mode
        && if table_paused {
            highlighted_at_pause
        } else {
            recently_changed
        }
}

fn changed_can_byte_mask(
    current: &canscope_core::CanFrame,
    previous: &canscope_core::CanFrame,
) -> u64 {
    let previous_payload = previous.payload();
    current
        .payload()
        .iter()
        .enumerate()
        .fold(0_u64, |mask, (index, current)| {
            if previous_payload.get(index) != Some(current) {
                mask | (1 << index)
            } else {
                mask
            }
        })
}

fn changed_trace_byte_mask(
    current: &canscope_core::TraceRecord,
    previous: &canscope_core::TraceRecord,
) -> u64 {
    if !current.same_identity(previous) {
        return 0;
    }
    let previous_payload = previous.payload();
    current
        .payload()
        .iter()
        .enumerate()
        .fold(0_u64, |mask, (index, current)| {
            if previous_payload.get(index) != Some(current) {
                mask | (1 << index)
            } else {
                mask
            }
        })
}

fn render_data_cell(
    ui: &mut Ui,
    frame: &canscope_core::TraceRecord,
    width: f32,
    changed_mask: u64,
    highlight_active: bool,
    animate: bool,
    now: f64,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (cell_rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(cell_rect);
    for (index, byte) in frame.payload().iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            egui::pos2(
                cell_rect.left() + DATA_CELL_LEFT_PADDING + index as f32 * DATA_BYTE_WIDTH,
                cell_rect.top() + 2.0,
            ),
            Vec2::new(DATA_BYTE_WIDTH, ROW_HEIGHT - 4.0),
        );
        if rect.left() >= cell_rect.right() {
            break;
        }
        if changed_mask & (1 << index) != 0
            && highlight_active
            && (!animate || (now * 4.0) as u64 % 2 == 0)
        {
            painter.rect_filled(rect, 0.0, palette.change_byte_bg);
        }
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{byte:02X}"),
            mono_font(10.5, 400),
            ui.visuals().text_color(),
        );
    }
}

fn decode_cached(
    state: &mut FrameTableState,
    session: &SessionRuntime,
    sequence: u64,
    row: &FrameRow,
) -> Result<Vec<canscope_app_core::DecodedSignal>, String> {
    let Some(frame) = row.frame.can_frame() else {
        return Ok(Vec::new());
    };
    let key = (
        sequence,
        frame.bus_id,
        frame.can_id,
        frame.is_extended,
        frame.data,
    );
    if let Some(signals) = state.decoded_cache.get(&key) {
        return signals.clone();
    }
    match session.decode_frame_signals(frame) {
        Ok(signals) => {
            if state.decoded_cache.len() >= 1_024 {
                state.decoded_cache.clear();
            }
            state.decoded_cache.insert(key, Ok(signals.clone()));
            Ok(signals)
        }
        Err(error) => {
            tracing::warn!(error = %error, "failed to decode frame signals for table");
            let message = error.to_string();
            state.decoded_cache.insert(key, Err(message.clone()));
            Err(message)
        }
    }
}

fn toggle_expanded_signals(
    state: &mut FrameTableState,
    session: &SessionRuntime,
    index: usize,
    sequence: u64,
    row: &FrameRow,
) -> Result<(), String> {
    if state.expanded_rows.contains_key(&index) {
        state.expanded_rows.remove(&index);
        return Ok(());
    }

    let signals = decode_cached(state, session, sequence, row)?;
    if !signals.is_empty() {
        state.expanded_rows.insert(index, signals);
    }
    Ok(())
}

fn select_row(state: &mut FrameTableState, index: usize, modifiers: egui::Modifiers, total: u64) {
    if modifiers.shift {
        let anchor = state.selection_anchor.unwrap_or(index);
        state.selected_indices.clear();
        for selected in anchor.min(index)..=anchor.max(index).min(total.saturating_sub(1) as usize)
        {
            state.selected_indices.insert(selected);
        }
    } else if modifiers.command || modifiers.ctrl {
        if !state.selected_indices.insert(index) {
            state.selected_indices.remove(&index);
        }
        state.selection_anchor = Some(index);
    } else {
        state.selected_indices.clear();
        state.selected_indices.insert(index);
        state.selection_anchor = Some(index);
    }
}

fn should_auto_follow_latest(
    enabled: bool,
    playback_state: PlaybackStatus,
    table_paused: bool,
    source_mode: bool,
) -> bool {
    enabled && playback_state == PlaybackStatus::Playing && !table_paused && !source_mode
}

fn matches_search(row: &FrameRow, query: &str, case_sensitive: bool, whole_word: bool) -> bool {
    let raw_query = query.trim();
    if raw_query.is_empty() {
        return false;
    }
    let query = if case_sensitive {
        raw_query.to_string()
    } else {
        raw_query.to_ascii_lowercase()
    };
    let id_query: String = query
        .strip_prefix("0x")
        .or_else(|| query.strip_prefix("0X"))
        .unwrap_or(&query)
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '_')
        .collect();
    let id = if case_sensitive {
        format!("{:X}", row.frame.identifier())
    } else {
        format!("{:x}", row.frame.identifier())
    };
    let hex = row
        .frame
        .payload()
        .iter()
        .map(|byte| {
            if case_sensitive {
                format!("{byte:02X}")
            } else {
                format!("{byte:02x}")
            }
        })
        .collect::<String>();
    let query_hex = query
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>();
    let name_matches = row.message_name.as_deref().is_some_and(|name| {
        let name = if case_sensitive {
            name.to_string()
        } else {
            name.to_ascii_lowercase()
        };
        if whole_word {
            name.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
                .any(|word| word == query)
        } else {
            name.contains(&query)
        }
    });
    name_matches
        || if whole_word {
            id == id_query || hex == query_hex
        } else {
            (!id_query.is_empty() && id.contains(&id_query)) || hex.contains(&query_hex)
        }
}

fn payload_hex(frame: &canscope_core::TraceRecord) -> String {
    frame
        .payload()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn payload_binary(frame: &canscope_core::TraceRecord) -> String {
    frame
        .payload()
        .iter()
        .map(|byte| format!("{byte:08b}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn copy_row(
    row: &FrameRow,
    previous_timestamp: Option<f64>,
    time_format: FrameTimeFormat,
    start_time: Option<&str>,
) -> String {
    let time = format_frame_time(
        row.frame.timestamp(),
        previous_timestamp,
        row.time_origin,
        time_format,
        row.start_time.as_deref().or(start_time),
    );
    format!(
        "{}\t{}\t0x{:X}\t{}\t{}\t{}",
        time,
        row.frame.channel_label(),
        row.frame.identifier(),
        row.message_name.as_deref().unwrap_or(""),
        if row.frame.is_tx() { "TX" } else { "RX" },
        payload_hex(&row.frame)
    )
}

fn render_properties_panel(ui: &mut Ui, state: &mut FrameTableState, session: &SessionRuntime) {
    let palette = crate::theme::palette(ui.ctx());
    let panel_rect = ui.max_rect();
    ui.painter()
        .rect_filled(panel_rect, 0.0, palette.bg_secondary);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        |header| {
            header.add_space(8.0);
            header.strong("报文属性");
            if state.selected_indices.len() > 1 {
                egui::Frame::new()
                    .fill(palette.accent)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(5, 1))
                    .show(header, |ui| {
                        ui.label(
                            egui::RichText::new(state.selected_indices.len().to_string())
                                .color(palette.bg_primary)
                                .strong(),
                        );
                    });
            }
            header.with_layout(Layout::right_to_left(Align::Center), |header| {
                if crate::ui::components::icon_button_ghost_with_color(
                    header,
                    Lucide::X,
                    13.0,
                    palette.text_secondary,
                    "关闭报文属性",
                    palette.bg_tertiary,
                    egui::Stroke::new(1.0, palette.border),
                )
                .clicked()
                {
                    state.show_properties = false;
                }
            });
        },
    );
    let header_bottom = panel_rect.top() + 27.0;
    ui.painter().line_segment(
        [
            egui::pos2(panel_rect.left(), header_bottom),
            egui::pos2(panel_rect.right(), header_bottom),
        ],
        egui::Stroke::new(1.0, palette.border),
    );

    let content_height = ui.available_height().max(0.0);
    let divider_height = content_height.min(4.0);
    let split_space = content_height - divider_height;
    let minimum_split = 60.0_f32.min(split_space / 2.0);
    let default_split = state.property_panel_split.unwrap_or(50.0).clamp(20.0, 80.0);
    let upper_height = (split_space * default_split / 100.0).clamp(
        minimum_split,
        (split_space - minimum_split).max(minimum_split),
    );
    let lower_height = (split_space - upper_height).max(0.0);
    let selected_row = state.selected_row.clone();
    let selected_previous_timestamp = state.selected_previous_timestamp;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), upper_height),
        Layout::top_down(Align::Min),
        |tree_ui| {
            if let Some(row) = selected_row.as_ref() {
                render_properties(tree_ui, state, session, row, selected_previous_timestamp);
            } else {
                tree_ui.vertical_centered_justified(|ui| {
                    ui.label("未选中报文");
                });
            }
        },
    );
    let (divider_rect, divider_response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), divider_height),
        Sense::drag(),
    );
    ui.painter().rect_filled(divider_rect, 0.0, palette.border);
    let divider_response = divider_response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if divider_response.dragged() && split_space > 0.0 {
        let current_split = state.property_panel_split.unwrap_or(default_split);
        state.property_panel_split = Some(
            (current_split + divider_response.drag_delta().y / split_space * 100.0)
                .clamp(20.0, 80.0),
        );
    }
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), lower_height),
        Layout::top_down(Align::Min),
        |data_ui| {
            if let Some(row) = selected_row.as_ref() {
                render_property_data(data_ui, state, row);
            } else {
                data_ui.vertical_centered_justified(|ui| {
                    ui.label("未选中报文");
                });
            }
        },
    );
}

fn render_properties(
    ui: &mut Ui,
    state: &mut FrameTableState,
    session: &SessionRuntime,
    row: &FrameRow,
    previous_timestamp: Option<f64>,
) {
    let palette = crate::theme::palette(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("frame-properties-tree")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::CollapsingHeader::new("基本信息")
                .id_salt("frame-properties-basic")
                .default_open(true)
                .show(ui, |ui| {
                    render_property_value(
                        ui,
                        "时间戳",
                        &format_frame_time(
                            row.frame.timestamp(),
                            previous_timestamp,
                            row.time_origin,
                            state.filter.time_format,
                            row.start_time.as_deref(),
                        ),
                    );
                    render_property_value(ui, "通道", &row.frame.channel_label());
                    let frame_type = match &row.frame {
                        canscope_core::TraceRecord::Can(frame) => {
                            render_property_value(
                                ui,
                                "CAN ID",
                                &format!(
                                    "{:0width$X}",
                                    frame.can_id,
                                    width = if frame.is_extended { 8 } else { 3 }
                                ),
                            );
                            render_property_value(
                                ui,
                                "帧格式",
                                if frame.is_extended {
                                    "扩展帧"
                                } else {
                                    "标准帧"
                                },
                            );
                            if frame.is_fd {
                                render_property_value(
                                    ui,
                                    "BRS",
                                    if frame.is_brs { "启用" } else { "未启用" },
                                );
                            }
                            if frame.is_error {
                                "ErrorFrame"
                            } else if frame.is_fd {
                                "CAN FD"
                            } else {
                                "CAN"
                            }
                        }
                        canscope_core::TraceRecord::Lin(frame) => {
                            render_property_value(ui, "LIN ID", &format!("{:02X}", frame.id));
                            if let Some(checksum) = frame.checksum {
                                render_property_value(ui, "Checksum", &format!("{checksum:02X}"));
                            }
                            "LIN"
                        }
                    };
                    let (foreground, background) = frame_type_badge_colors(&row.frame, palette);
                    render_property_badge(ui, "帧类型", frame_type, foreground, background);
                    render_property_value(ui, "方向", if row.frame.is_tx() { "TX" } else { "RX" });
                    render_property_value(ui, "长度", &row.frame.length().to_string());
                    render_property_value(
                        ui,
                        "数据长度",
                        &format!("{} bytes", row.frame.payload().len()),
                    );
                });
            if let Some(name) = row.message_name.as_deref() {
                egui::CollapsingHeader::new("DBC 信息")
                    .id_salt("frame-properties-dbc")
                    .default_open(true)
                    .show(ui, |ui| {
                        render_property_value(ui, "报文名称", name);
                    });
            }
            match decode_cached(state, session, row.frame.timestamp().to_bits(), row) {
                Ok(signals) if !signals.is_empty() => {
                    egui::CollapsingHeader::new("信号值")
                        .id_salt("frame-properties-signals")
                        .default_open(true)
                        .show(ui, |ui| {
                            for signal in signals {
                                let value = if signal.unit.is_empty() {
                                    format!("{}", signal.physical_value)
                                } else {
                                    format!("{} {}", signal.physical_value, signal.unit)
                                };
                                render_property_value(ui, &signal.name, &value);
                            }
                        });
                }
                Ok(_) => {}
                Err(error) => {
                    ui.colored_label(palette.error, format!("DBC 解码失败：{error}"));
                }
            }
        });
}

fn render_property_value(ui: &mut Ui, label: &str, value: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.allocate_ui_with_layout(
        Vec2::new((ui.available_width() - 12.0).max(0.0), 24.0),
        Layout::left_to_right(Align::Center),
        |row| {
            row.spacing_mut().item_spacing.x = 4.0;
            row.add(
                egui::Label::new(egui::RichText::new(label).color(palette.text_secondary))
                    .truncate(),
            );
            row.with_layout(Layout::right_to_left(Align::Center), |value_ui| {
                value_ui.add(egui::Label::new(egui::RichText::new(value).monospace()).truncate());
            });
        },
    );
}

fn render_property_badge(
    ui: &mut Ui,
    label: &str,
    value: &str,
    foreground: egui::Color32,
    background: egui::Color32,
) {
    let palette = crate::theme::palette(ui.ctx());
    ui.allocate_ui_with_layout(
        Vec2::new((ui.available_width() - 12.0).max(0.0), 24.0),
        Layout::left_to_right(Align::Center),
        |row| {
            row.spacing_mut().item_spacing.x = 4.0;
            row.add(
                egui::Label::new(egui::RichText::new(label).color(palette.text_secondary))
                    .truncate(),
            );
            row.with_layout(Layout::right_to_left(Align::Center), |value_ui| {
                egui::Frame::new()
                    .fill(background)
                    .corner_radius(egui::CornerRadius::same(2))
                    .inner_margin(egui::Margin::symmetric(5, 1))
                    .show(value_ui, |ui| {
                        ui.label(egui::RichText::new(value).color(foreground).strong());
                    });
            });
        },
    );
}

fn render_property_data(ui: &mut Ui, state: &mut FrameTableState, row: &FrameRow) {
    let palette = crate::theme::palette(ui.ctx());
    let bytes = row.frame.payload();
    ui.horizontal(|ui| {
        ui.label("数据");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(format!("{} bytes", bytes.len()));
        });
    });
    ui.separator();
    if bytes.is_empty() {
        ui.vertical_centered_justified(|ui| {
            ui.label(if row.frame.is_error() {
                "错误帧，无数据负载"
            } else {
                "无数据负载"
            });
        });
        return;
    }

    ui.horizontal(|ui| {
        ui.add_sized(Vec2::new(32.0, 18.0), egui::Label::new("偏移"));
        ui.add_sized(
            Vec2::new((ui.available_width() - 112.0).max(40.0), 18.0),
            egui::Label::new("Hex"),
        );
        ui.add_sized(Vec2::new(1.0, 14.0), egui::Label::new(""));
        ui.add(egui::Label::new("ASCII"));
    });
    egui::ScrollArea::both()
        .id_salt("frame-property-data")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (row_index, byte_row) in bytes.chunks(8).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.add_sized(
                        Vec2::new(32.0, 21.0),
                        egui::Label::new(
                            egui::RichText::new(format!("{:04X}", row_index * 8)).monospace(),
                        ),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (column_index, value) in byte_row.iter().copied().enumerate() {
                            let index = row_index * 8 + column_index;
                            let selected = state.selected_byte_index == Some(index);
                            let response = ui.add_sized(
                                Vec2::new(18.0, 21.0),
                                egui::Button::new(format!("{value:02X}"))
                                    .frame(false)
                                    .selected(selected),
                            );
                            let label =
                                format!("字节 {index}，十六进制 {value:02X}，十进制 {value}");
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, &label)
                            });
                            if response.clicked() {
                                state.selected_byte_index = Some(index);
                            }
                        }
                    });
                    ui.add_space(2.0);
                    let (divider, _) = ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(divider, 0.0, palette.border);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (column_index, value) in byte_row.iter().copied().enumerate() {
                            let index = row_index * 8 + column_index;
                            let selected = state.selected_byte_index == Some(index);
                            let character = if value.is_ascii_graphic() || value == b' ' {
                                char::from(value)
                            } else {
                                '.'
                            };
                            ui.add_sized(
                                Vec2::new(9.0, 21.0),
                                egui::Label::new(egui::RichText::new(character.to_string()).color(
                                    if selected {
                                        palette.accent
                                    } else {
                                        palette.text_secondary
                                    },
                                )),
                            );
                        }
                    });
                });
            }
        });
}

fn frame_type_label(frame_type: FrameType) -> &'static str {
    match frame_type {
        FrameType::Any => "所有类型",
        FrameType::Can => "CAN",
        FrameType::CanFd => "CAN FD",
        FrameType::Lin => "LIN",
        FrameType::Error => "错误帧",
    }
}

fn direction_label(direction: FrameDirection) -> &'static str {
    match direction {
        FrameDirection::Any => "任意方向",
        FrameDirection::Rx => "RX",
        FrameDirection::Tx => "TX",
    }
}

fn time_format_label(format: FrameTimeFormat) -> &'static str {
    match format {
        FrameTimeFormat::Absolute => "绝对时间",
        FrameTimeFormat::RelativeToStart => "相对起始",
        FrameTimeFormat::RelativeToPrev => "相邻间隔",
    }
}

pub(crate) fn benchmark_source_query_latency(
    session: &SessionRuntime,
    sample_count: usize,
) -> Result<serde_json::Value, String> {
    let filter = FrameFilter {
        can_id: "0x100".into(),
        data_hex: "00".into(),
        ..FrameFilter::default()
    };
    let mut state = FrameTableState::default();
    state.prepare_source_query(session.source_query_revision(), &filter);
    let context = egui::Context::default();
    let mut samples_ms = Vec::with_capacity(sample_count);

    for sample in 0..sample_count {
        let offset = match sample % 3 {
            0 => 0,
            1 => 50_000,
            _ => 99_000,
        };
        if sample > 0 {
            state.request_source_page(offset);
        }
        let started = std::time::Instant::now();
        let deadline = started + Duration::from_secs(5);
        loop {
            let _ = context.run_ui(egui::RawInput::default(), |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    state.load_requested_source_page(ui, session, &filter);
                });
            });
            if state
                .source_page
                .as_ref()
                .is_some_and(|page| page.offset == offset)
                && state.requested_source_page.is_none()
            {
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("SourceQuery timed out for offset {offset}"));
            }
            thread::sleep(Duration::from_millis(1));
        }
        let page = state
            .source_page
            .as_ref()
            .ok_or_else(|| format!("SourceQuery returned no page for offset {offset}"))?;
        if page.total != 100_000 || page.rows.len() != SOURCE_PAGE_SIZE {
            return Err(format!(
                "SourceQuery returned unexpected page shape: total={}, rows={}",
                page.total,
                page.rows.len()
            ));
        }
        samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }

    samples_ms.sort_by(f64::total_cmp);
    Ok(serde_json::json!({
        "requests": sample_count,
        "p50_ms": benchmark_percentile(&samples_ms, 0.50),
        "p95_ms": benchmark_percentile(&samples_ms, 0.95),
        "harness_poll_ms": 1,
        "includes_debounce": false,
    }))
}

pub(crate) fn benchmark_scroll_p95() -> Result<serde_json::Value, String> {
    let mut log = FrameLog::default();
    for index in 0..100_000 {
        log.append_benchmark_row(FrameRow {
            frame: canscope_core::TraceRecord::Can(canscope_core::CanFrame {
                timestamp: index as f64 * 0.01,
                bus_id: 0,
                can_id: 0x100,
                is_extended: false,
                is_remote: false,
                is_fd: false,
                is_brs: false,
                is_error: false,
                is_tx: false,
                dlc: 8,
                data: [0; 64],
            }),
            message_name: None,
            time_origin: 0.0,
            start_time: None,
        });
    }

    let session = SessionRuntime::default();
    let mut state = FrameTableState::default();
    let mut app_state = AppState::default();
    app_state.settings.frame.highlight_changes = false;
    app_state.settings.frame.auto_scroll = false;
    let context = egui::Context::default();
    let _ = context.run_ui(egui::RawInput::default(), |context| {
        egui::CentralPanel::default().show(context, |ui| {
            render(ui, &mut state, &mut app_state, &log, &session, 0, None);
        });
    });

    let mut frame_times_ms = Vec::with_capacity(100);
    for _ in 0..100 {
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        ));
        input.events = vec![
            egui::Event::PointerMoved(egui::Pos2::new(400.0, 400.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -56.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let started = std::time::Instant::now();
        let _ = context.run_ui(input, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render(ui, &mut state, &mut app_state, &log, &session, 0, None);
            });
        });
        frame_times_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    frame_times_ms.sort_by(f64::total_cmp);
    let p95 = benchmark_percentile(&frame_times_ms, 0.95);
    Ok(serde_json::json!({
        "rows": 100_000,
        "frames": frame_times_ms.len(),
        "p95_ms": p95,
        "budget_55fps_ms": 1000.0 / 55.0,
    }))
}

fn benchmark_percentile(samples: &[f64], quantile: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let index = (samples.len() as f64 * quantile).ceil() as usize - 1;
    samples[index.min(samples.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::FrameRow;
    use canscope_core::CanFrame;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    #[ignore = "manual SourceQuery worker end-to-end latency benchmark"]
    fn benchmark_source_query_worker_end_to_end_latency() {
        let directory =
            std::env::temp_dir().join(format!("canscope_source_query_e2e_{}", std::process::id()));
        let cache_dir = directory.join("cache");
        std::fs::create_dir_all(&directory).unwrap();
        let asc_path = directory.join("trace.asc");
        let mut asc = String::from(
            "date Wed Dec 31 13:15:30 2025\nbase hex timestamps absolute\nBegin Triggerblock Wed Dec 31 13:15:30 2025\n",
        );
        for index in 0..100_000 {
            asc.push_str(&format!(
                "{:.6} 1 100 Rx d 8 00 00 00 00 00 00 00 00\n",
                index as f64 / 1000.0
            ));
        }
        asc.push_str("End Triggerblock\n");
        std::fs::write(&asc_path, asc).unwrap();

        let mut session = SessionRuntime::default();
        session.begin_add_asc(&asc_path, &cache_dir);
        let indexing_deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !session.poll_index_task().unwrap() {
            assert!(
                std::time::Instant::now() < indexing_deadline,
                "ASC indexing timed out"
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        let filter = FrameFilter {
            can_id: "0x100".into(),
            data_hex: "00".into(),
            ..FrameFilter::default()
        };
        let mut table = FrameTableState::default();
        table.prepare_source_query(session.source_query_revision(), &filter);
        let table = Rc::new(RefCell::new(table));
        let table_for_ui = Rc::clone(&table);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                table_for_ui
                    .borrow_mut()
                    .load_requested_source_page(ui, &session, &filter);
            });

        let mut latencies_ms = Vec::with_capacity(30);
        for sample in 0..30 {
            let offset = match sample % 3 {
                0 => 0,
                1 => 50_000,
                _ => 99_000,
            };
            if sample > 0 {
                table.borrow_mut().request_source_page(offset);
            }
            let started = std::time::Instant::now();
            harness.run();
            let deadline = started + Duration::from_secs(5);
            loop {
                let state = table.borrow();
                if state
                    .source_page
                    .as_ref()
                    .is_some_and(|page| page.offset == offset)
                    && state.requested_source_page.is_none()
                {
                    break;
                }
                drop(state);
                assert!(
                    std::time::Instant::now() < deadline,
                    "SourceQuery response timed out for offset {offset}"
                );
                std::thread::sleep(Duration::from_millis(1));
                harness.run();
            }
            let page = table.borrow().source_page.clone().unwrap();
            assert_eq!(page.total, 100_000);
            assert_eq!(page.rows.len(), 512);
            latencies_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        }

        latencies_ms.sort_by(f64::total_cmp);
        let p50 = latencies_ms[(latencies_ms.len() * 50).div_ceil(100) - 1];
        let p95 = latencies_ms[(latencies_ms.len() * 95).div_ceil(100) - 1];
        println!(
            "SourceQuery UI end-to-end (100k ASC rows, page 512, 30 requests, worker repaint, 1ms harness wait): p50={p50:.3}ms, p95={p95:.3}ms"
        );
        drop(harness);
        drop(table);
        drop(session);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn display_snapshot_obeys_refresh_rate_and_pause_state() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x100));
        let mut state = FrameTableState::default();

        state.refresh_display_snapshot(&log, 10.0, 10);
        let first_snapshot = Arc::clone(state.display_snapshot.as_ref().unwrap());
        log.append_test_row(frame(2.0, 0x100));
        state.refresh_display_snapshot(&log, 10.05, 10);
        assert_eq!(
            state
                .display_snapshot
                .as_ref()
                .map(|snapshot| snapshot.len()),
            Some(1)
        );
        assert!(Arc::ptr_eq(
            state.display_snapshot.as_ref().unwrap(),
            &first_snapshot
        ));

        state.refresh_display_snapshot(&log, 10.11, 10);
        assert_eq!(
            state
                .display_snapshot
                .as_ref()
                .map(|snapshot| snapshot.len()),
            Some(2)
        );
        assert!(!Arc::ptr_eq(
            state.display_snapshot.as_ref().unwrap(),
            &first_snapshot
        ));

        state.table_paused = true;
        log.append_test_row(frame(3.0, 0x100));
        state.refresh_display_snapshot(&log, 10.5, 10);
        assert_eq!(
            state
                .display_snapshot
                .as_ref()
                .map(|snapshot| snapshot.len()),
            Some(2)
        );
    }

    #[test]
    fn filter_cache_tracks_appended_and_evicted_log_rows() {
        let mut log = FrameLog::default();
        let mut state = FrameTableState::default();
        log.append_test_row(frame(0.0, 0x100));
        log.append_test_row(frame(1.0, 0x200));
        state.filter.can_id = "0x100".into();
        state.update_debounced_filter(0.0);
        state.update_debounced_filter(FILTER_DEBOUNCE_SECONDS + 0.01);

        state.refresh(&log, None);

        assert_eq!(
            state.matching_sequences.iter().copied().collect::<Vec<_>>(),
            vec![0]
        );

        log.clear_test_rows();
        log.append_test_row(frame(2.0, 0x100));
        state.refresh(&log, None);

        assert_eq!(
            state.matching_sequences.iter().copied().collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn source_filter_is_applied_after_debounce_and_reschedules_on_change() {
        let mut state = FrameTableState::default();
        state.filter.can_id = "0x100".into();

        assert_eq!(state.update_debounced_filter(1.0), Some(0.2));
        assert_eq!(state.applied_filter, FrameFilter::default());
        let remaining = state.update_debounced_filter(1.1).unwrap();
        assert!((remaining - 0.1).abs() < 1e-9);
        assert!(state.update_debounced_filter(1.21).is_none());
        assert_eq!(state.applied_filter.can_id, "0x100");

        state.filter.can_id = "0x200".into();
        assert_eq!(state.update_debounced_filter(2.0), Some(0.2));
        assert_eq!(state.applied_filter.can_id, "0x100");
        assert!(state.update_debounced_filter(2.21).is_none());
        assert_eq!(state.applied_filter.can_id, "0x200");
    }

    #[test]
    fn filter_falls_back_to_in_memory_when_no_source_is_loaded() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x662));
        log.append_test_row(frame(1.1, 0x100));
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        {
            let mut state = state.borrow_mut();
            state.filter.can_id = "662".into();
            state.applied_filter = state.filter.clone();
        }
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });
        harness.run();
        let state = state.borrow();
        assert_eq!(state.matching_sequences.len(), 1);
        assert!(state.source_page.is_none());
        assert!(state.source_total.is_none());
    }

    #[test]
    fn paused_source_query_keeps_its_filter_and_revision_frozen() {
        let frozen_filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.applied_filter = frozen_filter.clone();
        state.source_filter = Some(frozen_filter.clone());
        state.source_revision = 7;
        state.table_paused = true;
        state.freeze_source_query(9);
        state.applied_filter.can_id = "0x200".into();

        let query = source_query_for_display(&state, 10).unwrap();
        assert_eq!(query.filter, frozen_filter);
        assert_eq!(query.revision, 7);
    }

    #[test]
    fn paused_playback_log_does_not_switch_to_source_mode_after_filter_edit() {
        let mut state = FrameTableState::default();
        state.table_paused = true;
        state.applied_filter.can_id = "0x100".into();

        assert!(source_query_for_display(&state, 1).is_none());
    }

    #[test]
    fn absolute_time_display_without_a_time_filter_does_not_activate_source_query() {
        let mut state = FrameTableState::default();
        state.applied_filter.time_format = FrameTimeFormat::Absolute;

        assert!(source_query_for_display(&state, 1).is_none());

        state.table_paused = true;
        state.freeze_source_query(1);
        assert!(state.paused_source_query.is_none());
    }

    #[test]
    fn source_query_ignores_time_format_unless_filtering_by_time_text() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            time_format: FrameTimeFormat::Absolute,
            ..FrameFilter::default()
        };
        assert_eq!(
            source_query_filter(&filter).unwrap().time_format,
            FrameTimeFormat::default()
        );

        let time_filter = FrameFilter {
            time_text: "11:31".into(),
            time_format: FrameTimeFormat::Absolute,
            ..FrameFilter::default()
        };
        assert_eq!(
            source_query_filter(&time_filter).unwrap().time_format,
            FrameTimeFormat::Absolute
        );
    }

    #[test]
    fn source_page_scroll_requests_are_deferred_and_keep_cached_total() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &filter);
        assert_eq!(state.requested_source_page, Some(0));

        state.source_page = Some(FramePage {
            total: 1_000,
            offset: 0,
            previous_timestamp: None,
            previous_frame: None,
            rows: Vec::new(),
        });
        state.source_total = Some(1_000);
        state.requested_source_page = None;
        state.request_source_page(512);

        assert_eq!(state.requested_source_page, Some(512));
        assert_eq!(state.source_page.as_ref().unwrap().offset, 0);
        assert_eq!(state.source_total, Some(1_000));
    }

    #[test]
    fn matching_async_source_response_populates_page_and_total() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &filter);
        state.dispatched_source_token = Some(state.source_request_token);
        let tag = SourceRequestTag {
            token: state.source_request_token,
            filter,
            revision: 7,
            offset: 0,
        };

        state.apply_source_page_response(SourcePageResponse {
            tag,
            result: Ok(FramePage {
                total: 1,
                offset: 0,
                previous_timestamp: None,
                previous_frame: None,
                rows: vec![FrameRow {
                    frame: canscope_core::TraceRecord::Can(canscope_core::CanFrame {
                        timestamp: 0.0,
                        bus_id: 0,
                        can_id: 0x100,
                        is_extended: false,
                        is_remote: false,
                        is_fd: true,
                        is_brs: false,
                        is_error: false,
                        is_tx: false,
                        dlc: 64,
                        data: [0xAA; 64],
                    }),
                    message_name: None,
                    time_origin: 0.0,
                    start_time: None,
                }],
            }),
        });

        assert_eq!(state.source_total, Some(1));
        assert_eq!(state.source_max_payload_len, 64);
        assert_eq!(state.source_page.as_ref().map(|page| page.offset), Some(0));
        assert_eq!(state.requested_source_page, None);
        assert_eq!(state.dispatched_source_token, None);
    }

    #[test]
    fn stale_async_source_response_is_rejected_after_filter_change() {
        let first_filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let next_filter = FrameFilter {
            can_id: "0x200".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &first_filter);
        let stale_tag = SourceRequestTag {
            token: state.source_request_token,
            filter: first_filter,
            revision: 7,
            offset: 0,
        };
        state.prepare_source_query(7, &next_filter);

        state.apply_source_page_response(SourcePageResponse {
            tag: stale_tag,
            result: Ok(FramePage {
                total: 1,
                offset: 0,
                previous_timestamp: None,
                previous_frame: None,
                rows: Vec::new(),
            }),
        });

        assert_eq!(state.source_filter.as_ref(), Some(&next_filter));
        assert_eq!(state.source_total, None);
        assert_eq!(state.source_page, None);
        assert_eq!(state.requested_source_page, Some(0));
    }

    #[test]
    fn stale_async_source_response_is_rejected_after_revision_and_page_change() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &filter);
        let stale_tag = SourceRequestTag {
            token: state.source_request_token,
            filter: filter.clone(),
            revision: 7,
            offset: 0,
        };
        state.prepare_source_query(8, &filter);
        state.request_source_page(512);

        state.apply_source_page_response(SourcePageResponse {
            tag: stale_tag,
            result: Ok(FramePage {
                total: 1_000,
                offset: 0,
                previous_timestamp: None,
                previous_frame: None,
                rows: Vec::new(),
            }),
        });

        assert_eq!(state.source_revision, 8);
        assert_eq!(state.requested_source_page, Some(512));
        assert_eq!(state.source_total, None);
        assert_eq!(state.source_page, None);
    }

    #[test]
    fn matching_async_source_error_is_visible() {
        let filter = FrameFilter {
            can_id: "0x100".into(),
            ..FrameFilter::default()
        };
        let mut state = FrameTableState::default();
        state.prepare_source_query(7, &filter);
        let tag = SourceRequestTag {
            token: state.source_request_token,
            filter,
            revision: 7,
            offset: 0,
        };

        state.apply_source_page_response(SourcePageResponse {
            tag,
            result: Err("database unavailable".into()),
        });

        assert_eq!(state.source_error.as_deref(), Some("database unavailable"));
        assert_eq!(state.requested_source_page, Some(0));
    }

    #[test]
    fn expanded_signal_rows_preserve_frame_order() {
        let expanded =
            BTreeMap::from([(1, vec![signal("A"), signal("B")]), (3, vec![signal("C")])]);
        assert!(matches!(
            flattened_row(0, &expanded),
            Some(FlattenedRow::Frame(0))
        ));
        assert!(matches!(
            flattened_row(1, &expanded),
            Some(FlattenedRow::Frame(1))
        ));
        assert!(matches!(
            flattened_row(2, &expanded),
            Some(FlattenedRow::Signal(1, 0))
        ));
        assert!(matches!(
            flattened_row(3, &expanded),
            Some(FlattenedRow::Signal(1, 1))
        ));
        assert!(matches!(
            flattened_row(4, &expanded),
            Some(FlattenedRow::Frame(2))
        ));
        assert!(matches!(
            flattened_row(5, &expanded),
            Some(FlattenedRow::Frame(3))
        ));
        assert!(matches!(
            flattened_row(6, &expanded),
            Some(FlattenedRow::Signal(3, 0))
        ));
        assert!(matches!(
            flattened_row(7, &expanded),
            Some(FlattenedRow::Frame(4))
        ));
        assert_eq!(flattened_index(4, &expanded), 7);
    }

    #[test]
    fn time_cell_disclosure_expands_decoded_dbc_signals() {
        let dbc_path = std::env::temp_dir().join(format!(
            "canscope_frame_table_expand_ui_{}.dbc",
            std::process::id()
        ));
        std::fs::write(
            &dbc_path,
            "BO_ 291 ExampleMessage: 1 ECU\n SG_ Speed : 0|8@1+ (0.5,1) [0|127.5] \"km/h\" ECU\n",
        )
        .unwrap();

        let mut session = SessionRuntime::default();
        session.import_dbc(&dbc_path).unwrap();
        session.bind_dbc(0, true, vec![dbc_path.clone()]).unwrap();
        let mut row = frame(1.0, 291);
        if let canscope_core::TraceRecord::Can(frame) = &mut row.frame {
            frame.dlc = 1;
            frame.data[0] = 42;
        }
        row.message_name = Some("ExampleMessage".into());
        let mut log = FrameLog::default();
        log.append_test_row(row);
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("展开信号").click();
        harness.run();
        assert_eq!(state.borrow().expanded_rows[&0][0].physical_value, 22.0);
        assert!(state.borrow().selected_indices.is_empty());
        harness.get_by_label("Speed");
        harness.get_by_label("22.000000");
        harness.get_by_label("km/h");
        harness.get_by_label("收起信号").click();
        harness.run();
        assert!(!state.borrow().expanded_rows.contains_key(&0));
        std::fs::remove_file(dbc_path).unwrap();
    }

    #[test]
    fn change_highlights_compare_bytes_against_last_same_id_frame() {
        let mut log = FrameLog::default();
        let mut first = frame(0.0, 0x100);
        if let canscope_core::TraceRecord::Can(frame) = &mut first.frame {
            frame.dlc = 2;
            frame.data[0] = 0x11;
            frame.data[1] = 0x22;
        }
        let mut other_id = frame(0.1, 0x200);
        if let canscope_core::TraceRecord::Can(frame) = &mut other_id.frame {
            frame.dlc = 2;
            frame.data[0] = 0x33;
        }
        let mut changed = frame(0.2, 0x100);
        if let canscope_core::TraceRecord::Can(frame) = &mut changed.frame {
            frame.dlc = 2;
            frame.data[0] = 0x11;
            frame.data[1] = 0x44;
        }
        log.append_test_row(first);
        log.append_test_row(other_id);
        log.append_test_row(changed);

        let mut state = FrameTableState::default();
        state.refresh_change_highlights(&log, 10.0);

        assert_eq!(
            state.changed_by_sequence.get(&2).map(|(mask, _)| *mask),
            Some(0b10)
        );
        assert!(!state.changed_by_sequence.contains_key(&1));
    }

    #[test]
    fn source_query_rows_do_not_keep_change_highlights() {
        assert!(!should_highlight_changed_bytes(true, false, true, false));
        assert!(should_highlight_changed_bytes(false, false, true, false));
        assert!(should_highlight_changed_bytes(false, true, false, true));
    }

    #[test]
    fn paused_highlights_are_frozen_at_pause_time() {
        let mut state = FrameTableState::default();
        state.changed_by_sequence.insert(4, (4, 10.0));
        state.changed_by_sequence.insert(5, (5, 9.5));
        state.changed_by_sequence.insert(6, (6, 9.0));
        state.changed_by_sequence.insert(7, (7, 10.1));

        state.freeze_highlights(10.0);

        assert_eq!(state.paused_highlight_sequences, BTreeSet::from([4, 5]));
    }

    #[test]
    fn row_selection_supports_toggle_and_shift_ranges() {
        let mut state = FrameTableState::default();
        select_row(&mut state, 2, egui::Modifiers::default(), 8);

        let mut ctrl = egui::Modifiers::default();
        ctrl.ctrl = true;
        select_row(&mut state, 5, ctrl, 8);
        assert_eq!(state.selected_indices, BTreeSet::from([2, 5]));

        let mut shift = egui::Modifiers::default();
        shift.shift = true;
        select_row(&mut state, 4, shift, 8);
        assert_eq!(state.selected_indices, BTreeSet::from([4, 5]));
    }

    #[test]
    fn auto_follow_requires_active_unpaused_playback_and_live_rows() {
        assert!(should_auto_follow_latest(
            true,
            PlaybackStatus::Playing,
            false,
            false
        ));
        assert!(!should_auto_follow_latest(
            false,
            PlaybackStatus::Playing,
            false,
            false
        ));
        for playback_state in [PlaybackStatus::Paused, PlaybackStatus::Stopped] {
            assert!(!should_auto_follow_latest(
                true,
                playback_state,
                false,
                false
            ));
        }
        assert!(!should_auto_follow_latest(
            true,
            PlaybackStatus::Playing,
            true,
            false
        ));
        assert!(!should_auto_follow_latest(
            true,
            PlaybackStatus::Playing,
            false,
            true
        ));
    }

    #[test]
    fn search_matches_message_id_and_payload_case_insensitively() {
        let mut row = frame(0.0, 0x18FEF100);
        if let canscope_core::TraceRecord::Can(frame) = &mut row.frame {
            frame.dlc = 2;
            frame.data[..2].copy_from_slice(&[0xAA, 0xBB]);
        }
        row.message_name = Some("EngineStatus".into());
        assert!(matches_search(&row, "enginestatus", false, false));
        assert!(matches_search(&row, "0x18FEF100", false, false));
        assert!(matches_search(&row, "aa bb", false, false));
        assert!(matches_search(&row, "EngineStatus", true, true));
        assert!(!matches_search(&row, "engine", true, true));
        assert!(!matches_search(&row, "unknown", false, false));
    }

    #[test]
    fn pause_button_freezes_the_displayed_frame_log() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x100));
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("暂停表格").click();
        harness.run();

        let state = state.borrow();
        assert!(state.table_paused);
        assert_eq!(state.paused_snapshot.as_ref().map(FrameLog::len), Some(1));
    }

    #[test]
    fn row_mark_star_toggles_without_selecting_the_row() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x100));
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("标记").click();
        harness.run();
        assert!(state.borrow().marked_indices.contains(&0));
        assert!(state.borrow().selected_indices.is_empty());
        assert!(!state.borrow().show_properties);

        harness.get_by_label("取消标记").click();
        harness.run();
        assert!(!state.borrow().marked_indices.contains(&0));
    }

    #[test]
    fn selecting_frame_does_not_open_properties_panel() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x100));
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        let row_position = egui::pos2(300.0, 80.0);
        harness.event(egui::Event::PointerButton {
            pos: row_position,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: row_position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();

        let state = state.borrow();
        assert_eq!(state.selected_indices, BTreeSet::from([0]));
        assert!(state.selected_row.is_some());
        assert!(!state.show_properties);
    }

    #[test]
    fn statusbar_shows_legacy_cache_and_direction_metrics() {
        let mut log = FrameLog::default();
        let mut received = frame(0.0, 0x100);
        if let canscope_core::TraceRecord::Can(frame) = &mut received.frame {
            frame.is_error = true;
        }
        log.append_test_row(received);
        let mut transmitted = frame(0.1, 0x101);
        if let canscope_core::TraceRecord::Can(frame) = &mut transmitted.frame {
            frame.is_tx = true;
        }
        log.append_test_row(transmitted);
        let mut state = FrameTableState::default();
        state.table_paused = true;
        let app_state = AppState::default();
        let session = SessionRuntime::default();
        let statusbar_rect = std::cell::Cell::new(None);
        let harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                let table_height = frame_table_body_height(ui);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), table_height),
                    Layout::left_to_right(Align::Min),
                    |_| {},
                );
                statusbar_rect.set(Some(render_statusbar(
                    ui, &state, &app_state, &session, &log, false, 2, 2,
                )));
            });

        let statusbar_rect = statusbar_rect.get().expect("statusbar should render");
        assert!(
            (statusbar_rect.height() - STATUSBAR_HEIGHT).abs() < 0.01,
            "statusbar should keep its designed height: {statusbar_rect:?}"
        );
        for label in [
            "已暂停",
            "2 / 2",
            "Err: 1",
            "TX: 1",
            "RX: 1",
            "缓存估算: 0.0 MB",
        ] {
            let rect = harness.get_by_label(label).rect();
            assert!(
                (rect.center().y - statusbar_rect.center().y).abs() < 1.0,
                "{label} should be centered within the statusbar: {rect:?} vs {statusbar_rect:?}"
            );
        }
        harness.get_by_label("RX: 1");
        harness.get_by_label("TX: 1");
        harness.get_by_label("Err: 1");
        harness.get_by_label("2 / 2");
    }

    #[test]
    fn cache_estimate_text_shares_a_baseline() {
        assert_eq!(
            cache_estimate_job(0.0, egui::Color32::WHITE).sections.len(),
            1,
            "the cache estimate must stay in a single TextFormat"
        );

        let baselines = std::cell::Cell::new(None);
        let mut harness = Harness::builder()
            .with_size([300.0, 80.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                ui.ctx().set_fonts(crate::fonts::load_font_definitions());
                ui.ctx().fonts_mut(|fonts| {
                    let galley = fonts.layout_job(cache_estimate_job(0.0, egui::Color32::WHITE));
                    let row = galley
                        .rows
                        .first()
                        .expect("cache estimate should have a row");
                    let baseline = |chr: char| {
                        row.glyphs
                            .iter()
                            .find(|glyph| glyph.chr == chr)
                            .unwrap_or_else(|| panic!("cache estimate should contain {chr}"))
                            .pos
                            .y
                    };
                    baselines.set(Some((baseline('缓'), baseline('0'), baseline('M'))));
                });
            });
        harness.run();

        let (cjk, zero, latin) = baselines.get().expect("text baselines should be measured");
        assert_eq!(cjk, zero, "CJK and digits should share a baseline");
        assert_eq!(cjk, latin, "CJK and Latin letters should share a baseline");
    }

    #[test]
    fn auto_follow_returns_to_latest_row_after_manual_scroll() {
        let mut log = FrameLog::default();
        for index in 0..40 {
            log.append_test_row(frame(index as f64, 0x100));
        }
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        app_state.borrow_mut().settings.frame.time_format = FrameTimeFormat::RelativeToStart;
        app_state.borrow_mut().settings.frame.highlight_changes = false;
        app_state.borrow_mut().session.playback.state = PlaybackStatus::Playing;
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 300.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });
        let latest_row = harness.get_by_label("39.000000").rect();

        harness.hover_at(egui::pos2(400.0, 180.0));
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();

        let latest_row_after_scroll = harness.get_by_label("39.000000").rect();
        assert_eq!(latest_row_after_scroll.top(), latest_row.top());
        assert!(app_state.borrow().settings.frame.auto_scroll);
    }

    #[test]
    fn properties_panel_renders_legacy_sections_and_selectable_bytes() {
        let mut row = frame(1.0, 0x123);
        if let canscope_core::TraceRecord::Can(frame) = &mut row.frame {
            frame.is_fd = true;
            frame.is_brs = true;
            frame.dlc = 3;
            frame.data[..3].copy_from_slice(&[0x41, 0x20, 0xff]);
        }
        row.message_name = Some("ExampleMessage".into());
        assert_eq!(row.frame.type_label(), "CAN FD");
        let mut log = FrameLog::default();
        log.append_test_row(row.clone());
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        state.borrow_mut().selected_row = Some(row);
        state.borrow_mut().selected_indices.insert(0);
        state.borrow_mut().show_properties = true;
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("基本信息");
        harness.get_by_label("时间戳");
        harness.get_by_label("帧格式");
        harness.get_by_label("CAN FD");
        harness.get_by_label("BRS");
        harness.get_by_label("启用");
        harness.get_by_label("数据长度");
        harness.get_by_label("DBC 信息");
        harness.get_by_label("ExampleMessage");
        let frame_format_label = harness.get_by_label("帧格式").rect();
        let frame_format_value = harness.get_by_label("标准帧").rect();
        let timestamp_label = harness.get_by_label("时间戳").rect();
        let message_name_value = harness.get_by_label("ExampleMessage").rect();
        let panel_right = harness.get_by_label("关闭报文属性").rect().right();
        assert_eq!(frame_format_label.left(), timestamp_label.left());
        assert_eq!(frame_format_value.right(), message_name_value.right());
        assert_eq!(frame_format_value.right(), panel_right - 12.0);
        harness.get_by_label("数据");
        harness.get_by_label("偏移");
        harness.get_by_label("Hex");
        harness.get_by_label("ASCII");
        harness
            .get_by_label("字节 0，十六进制 41，十进制 65")
            .click();
        harness.run();

        assert_eq!(state.borrow().selected_byte_index, Some(0));
    }

    #[test]
    fn dragging_properties_panel_width_accumulates_frame_deltas() {
        let log = FrameLog::default();
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState {
            show_properties: true,
            ..FrameTableState::default()
        }));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([1000.0, 400.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        let close_button = harness.get_by_label("关闭报文属性").rect();
        let start = egui::pos2(close_button.right() + 1.0, 150.0);
        let end = start + egui::vec2(60.0, 0.0);
        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        let expanded_width = state.borrow().property_panel_width.unwrap();
        assert!(expanded_width > 280.0);

        harness.hover_at(end);
        harness.run();
        assert_eq!(state.borrow().property_panel_width, Some(expanded_width));
        harness.drop_at(end);
        harness.run();
    }

    #[test]
    fn marked_row_star_uses_a_solid_fill() {
        let color = crate::theme::ACCENT;
        let unmarked_svg = frame_mark_star_svg(color, false);
        let marked_svg = frame_mark_star_svg(color, true);
        let fill = format!(
            "fill=\"#{:02x}{:02x}{:02x}\"",
            color.r(),
            color.g(),
            color.b()
        );

        assert!(unmarked_svg.contains("fill=\"none\""));
        assert!(marked_svg.contains(&fill));
    }

    #[test]
    fn frame_settings_modal_applies_only_on_confirm() {
        let log = FrameLog::default();
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("打开报文监控设置").click();
        harness.run();
        assert!(state.borrow().settings_window.is_open());
        let time_column = harness.get_by_label("时间").rect();
        let channel_column = harness.get_by_label("通道").rect();
        assert!(
            channel_column.left() - time_column.left() > 150.0,
            "display columns should use the legacy two-column grid"
        );
        harness.get_by_label("行为").click();
        harness.run();
        harness.get_by_label("变化字节高亮").click();
        harness.run();
        assert!(app_state.borrow().settings.frame.highlight_changes);
        harness.get_by_label("取消").click();
        harness.run();
        assert!(app_state.borrow().settings.frame.highlight_changes);

        harness.get_by_label("打开报文监控设置").click();
        harness.run();
        harness.get_by_label("行为").click();
        harness.run();
        harness.get_by_label("变化字节高亮").click();
        harness.run();
        harness.get_by_label("确定").click();
        harness.run();
        assert!(!app_state.borrow().settings.frame.highlight_changes);
    }

    #[test]
    fn default_table_columns_match_legacy_and_fill_the_viewport() {
        let settings = canscope_app_core::FrameSettings::default();
        let columns = visible_frame_columns(&settings, false);

        assert_eq!(
            &settings.column_widths[..8],
            &[120.0, 55.0, 50.0, 120.0, 60.0, 44.0, 40.0, 0.0]
        );
        assert_eq!(
            columns,
            vec![
                FrameColumn::Time,
                FrameColumn::Channel,
                FrameColumn::CanId,
                FrameColumn::Type,
                FrameColumn::Direction,
                FrameColumn::Dlc,
                FrameColumn::Data,
            ]
        );
        let widths = effective_column_widths(&settings, &columns, 900.0, 0);
        let table_width = UTILITY_COLUMN_WIDTH
            + columns
                .iter()
                .map(|column| widths[column_index(*column)])
                .sum::<f32>();
        assert_eq!(table_width, 900.0);
        let wide_widths = effective_column_widths(&settings, &columns, 1800.0, 0);
        let wide_table_width = UTILITY_COLUMN_WIDTH
            + columns
                .iter()
                .map(|column| wide_widths[column_index(*column)])
                .sum::<f32>();
        assert_eq!(wide_table_width, 1800.0);
        let mut resized_settings = settings.clone();
        resized_settings.column_widths[column_index(FrameColumn::Data)] = 400.0;
        let resized_widths = effective_column_widths(&resized_settings, &columns, 900.0, 0);
        assert_eq!(
            resized_widths[column_index(FrameColumn::Data)],
            900.0
                - UTILITY_COLUMN_WIDTH
                - columns
                    .iter()
                    .filter(|column| **column != FrameColumn::Data)
                    .map(|column| resized_widths[column_index(*column)])
                    .sum::<f32>()
        );
        assert!(visible_frame_columns(&settings, true).contains(&FrameColumn::Name));
        assert!(!settings.visible_columns.contains(&FrameColumn::Signals));
    }

    #[test]
    fn legacy_signal_column_setting_uses_expandable_rows_instead() {
        let mut settings = canscope_app_core::FrameSettings::default();
        settings.visible_columns = vec![FrameColumn::Time, FrameColumn::Signals];

        assert_eq!(
            visible_frame_columns(&settings, true),
            vec![FrameColumn::Time]
        );

        settings.visible_columns = vec![FrameColumn::Signals];
        assert_eq!(
            visible_frame_columns(&settings, true),
            canscope_app_core::FrameSettings::default().visible_columns
        );
    }

    #[test]
    fn long_payload_expands_the_data_column_for_horizontal_scrolling() {
        let settings = canscope_app_core::FrameSettings::default();
        let columns = visible_frame_columns(&settings, false);
        let widths = effective_column_widths(&settings, &columns, 900.0, 64);
        let data_width = widths[column_index(FrameColumn::Data)];
        let table_width = UTILITY_COLUMN_WIDTH
            + columns
                .iter()
                .map(|column| widths[column_index(*column)])
                .sum::<f32>();

        assert_eq!(data_width, data_payload_content_width(64));
        assert!(table_width > 900.0);
        assert_eq!(
            data_payload_content_width(65),
            data_payload_content_width(64)
        );
    }

    fn assert_header_and_virtual_rows_share_width(has_dbc: bool) {
        let data_positions = Rc::new(RefCell::new(None));
        let data_positions_for_ui = Rc::clone(&data_positions);
        let body_width = Rc::new(RefCell::new(None));
        let body_width_for_ui = Rc::clone(&body_width);
        let mut harness = Harness::builder()
            .with_size([600.0, 120.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("frame-table-alignment-test")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut settings = canscope_app_core::FrameSettings::default();
                        let columns = visible_frame_columns(&settings, has_dbc);
                        let widths =
                            effective_column_widths(&settings, &columns, ui.available_width(), 64);
                        let header_origin = ui.cursor().min.x;
                        let data_header_start = header_origin
                            + UTILITY_COLUMN_WIDTH
                            + columns
                                .iter()
                                .take_while(|column| **column != FrameColumn::Data)
                                .map(|column| widths[column_index(*column)])
                                .sum::<f32>();
                        let total_width = render_column_header(
                            ui,
                            &mut FrameTableState::default(),
                            &mut settings,
                            &columns,
                            &widths,
                        );
                        ui.set_width(total_width);

                        let frame = canscope_core::TraceRecord::Can(CanFrame {
                            timestamp: 0.0,
                            bus_id: 0,
                            can_id: 0x100,
                            is_extended: false,
                            is_remote: false,
                            is_fd: true,
                            is_brs: false,
                            is_error: false,
                            is_tx: false,
                            dlc: 64,
                            data: [0xAA; 64],
                        });
                        let body = egui::ScrollArea::vertical()
                            .id_salt("frame-table-alignment-rows-test")
                            .auto_shrink([false, false])
                            .show_rows(ui, ROW_HEIGHT, 1, |ui, _| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.allocate_exact_size(
                                        Vec2::new(UTILITY_COLUMN_WIDTH, ROW_HEIGHT),
                                        Sense::hover(),
                                    );
                                    for column in &columns {
                                        let width = widths[column_index(*column)];
                                        if *column == FrameColumn::Data {
                                            let data_row_start = ui.cursor().min.x;
                                            render_data_cell(
                                                ui, &frame, width, 0, false, false, 0.0,
                                            );
                                            *data_positions_for_ui.borrow_mut() = Some((
                                                data_header_start,
                                                data_row_start,
                                                total_width,
                                            ));
                                        } else if *column == FrameColumn::Time {
                                            render_disclosure_cell(
                                                ui,
                                                width,
                                                "2.88".into(),
                                                true,
                                                false,
                                            );
                                        } else if *column == FrameColumn::Type {
                                            let (foreground, background) = frame_type_badge_colors(
                                                &frame,
                                                crate::theme::palette(ui.ctx()),
                                            );
                                            render_badge_cell(
                                                ui,
                                                width,
                                                frame.type_label(),
                                                foreground,
                                                background,
                                            );
                                        } else if *column == FrameColumn::Direction {
                                            render_badge_cell(
                                                ui,
                                                width,
                                                "RX",
                                                TEXT_SECONDARY,
                                                color_with_alpha(TEXT_SECONDARY, 0.10),
                                            );
                                        } else {
                                            render_text_cell(
                                                ui,
                                                width,
                                                "value".into(),
                                                mono_font(11.0, 400),
                                                crate::theme::TEXT_PRIMARY,
                                            );
                                        }
                                    }
                                });
                            });
                        *body_width_for_ui.borrow_mut() = Some(body.inner_rect.width());
                    });
            });
        harness.run();

        let (header_start, row_start, total_width) =
            data_positions.borrow().expect("table cells were rendered");
        let body_width = body_width.borrow().expect("virtual body was rendered");
        assert_eq!(header_start, row_start);
        assert_eq!(total_width, body_width);
    }

    #[test]
    fn header_and_virtual_rows_share_width_with_and_without_dbc() {
        for has_dbc in [false, true] {
            assert_header_and_virtual_rows_share_width(has_dbc);
        }
    }

    #[test]
    fn matching_rows_track_and_reset_the_longest_payload() {
        let mut log = FrameLog::default();
        log.append_test_row(FrameRow {
            frame: canscope_core::TraceRecord::Can(canscope_core::CanFrame {
                timestamp: 0.0,
                bus_id: 0,
                can_id: 0x100,
                is_extended: false,
                is_remote: false,
                is_fd: true,
                is_brs: false,
                is_error: false,
                is_tx: false,
                dlc: 64,
                data: [0xAA; 64],
            }),
            message_name: None,
            time_origin: 0.0,
            start_time: None,
        });

        let mut state = FrameTableState::default();
        state.refresh(&log, None);
        assert_eq!(state.matching_max_payload_len, 64);

        state.applied_filter.can_id = "0x101".into();
        state.refresh(&log, None);
        assert_eq!(state.matching_max_payload_len, 0);
    }

    #[test]
    fn dragging_a_table_header_boundary_updates_its_column_width() {
        let settings = Rc::new(RefCell::new(canscope_app_core::FrameSettings::default()));
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let origin = Rc::new(RefCell::new(egui::Pos2::ZERO));
        let settings_for_ui = Rc::clone(&settings);
        let state_for_ui = Rc::clone(&state);
        let origin_for_ui = Rc::clone(&origin);
        let mut harness = Harness::builder()
            .with_size([900.0, 100.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                *origin_for_ui.borrow_mut() = ui.cursor().min;
                let mut settings = settings_for_ui.borrow_mut();
                let columns = visible_frame_columns(&settings, false);
                let widths = effective_column_widths(&settings, &columns, ui.available_width(), 0);
                render_column_header(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut settings,
                    &columns,
                    &widths,
                );
            });
        let start = *origin.borrow() + egui::vec2(UTILITY_COLUMN_WIDTH + 120.0, 16.0);
        let end = start + egui::vec2(40.0, 0.0);

        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        assert_eq!(
            state.borrow().resizing_column,
            Some(column_index(FrameColumn::Time))
        );
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();

        assert_eq!(settings.borrow().column_widths[0], 160.0);
    }

    #[test]
    fn dragging_the_filled_data_column_boundary_expands_it() {
        let settings = Rc::new(RefCell::new(canscope_app_core::FrameSettings::default()));
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let layout = Rc::new(RefCell::new(None));
        let settings_for_ui = Rc::clone(&settings);
        let state_for_ui = Rc::clone(&state);
        let layout_for_ui = Rc::clone(&layout);
        let mut harness = Harness::builder()
            .with_size([1600.0, 100.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                let mut settings = settings_for_ui.borrow_mut();
                let columns = visible_frame_columns(&settings, false);
                let widths = effective_column_widths(&settings, &columns, 1200.0, 0);
                let total_width = UTILITY_COLUMN_WIDTH
                    + columns
                        .iter()
                        .map(|column| widths[column_index(*column)])
                        .sum::<f32>();
                if layout_for_ui.borrow().is_none() {
                    *layout_for_ui.borrow_mut() = Some((ui.cursor().min, total_width));
                }
                render_column_header(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut settings,
                    &columns,
                    &widths,
                );
            });
        let (origin, total_width) = layout.borrow().unwrap();
        let start = origin + egui::vec2(total_width, 16.0);
        let end = start + egui::vec2(80.0, 0.0);

        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        assert_eq!(
            settings.borrow().column_widths[column_index(FrameColumn::Data)],
            0.0
        );
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();

        let settings = settings.borrow();
        let columns = visible_frame_columns(&settings, false);
        let widths = effective_column_widths(&settings, &columns, 1200.0, 0);
        assert_eq!(
            widths[column_index(FrameColumn::Data)],
            total_width
                - UTILITY_COLUMN_WIDTH
                - columns
                    .iter()
                    .filter(|column| **column != FrameColumn::Data)
                    .map(|column| widths[column_index(*column)])
                    .sum::<f32>()
                + 80.0
        );
    }

    #[test]
    fn search_filter_and_properties_panels_toggle_from_the_toolbar() {
        let log = FrameLog::default();
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        assert!(!state.borrow().search_open);
        assert!(!state.borrow().filter_bar_open);
        harness.get_by_label("查找报文").click();
        harness.run();
        assert!(state.borrow().search_open);

        harness.get_by_label("打开筛选").click();
        harness.run();
        assert!(state.borrow().filter_bar_open);

        harness.get_by_label("查看报文属性").click();
        harness.run();
        assert!(state.borrow().show_properties);
        harness.get_by_label("关闭报文属性").click();
        harness.run();
        assert!(!state.borrow().show_properties);
    }

    #[test]
    fn filter_cells_match_legacy_controls_and_follow_column_widths() {
        let log = FrameLog::default();
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        state.borrow_mut().filter_bar_open = true;
        state.borrow_mut().filter.can_id = "0x12".into();
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        let time = harness.get_by_label("时间筛选").rect();
        let channel = harness.get_by_label("通道筛选").rect();
        let can_id = harness.get_by_label("CAN ID筛选").rect();
        let frame_type = harness.get_by_label("报文类型筛选").rect();
        let direction = harness.get_by_label("报文方向筛选").rect();
        let dlc = harness.get_by_label("DLC筛选").rect();
        let data = harness.get_by_label("数据筛选").rect();
        assert!((channel.left() - time.left() - 120.0).abs() < 1.0);
        assert!(
            (can_id.left() - channel.left() - 55.0).abs() < 1.0,
            "channel {channel:?}, CAN ID {can_id:?}"
        );
        assert!((frame_type.left() - can_id.left() - 50.0).abs() < 1.0);
        assert!((direction.left() - frame_type.left() - 60.0).abs() < 1.0);
        assert!((dlc.left() - direction.left() - 44.0).abs() < 1.0);
        assert!(
            (data.left() - dlc.left() - 40.0).abs() < 1.0,
            "DLC {dlc:?}, data {data:?}"
        );
    }

    #[test]
    fn filter_select_background_matches_legacy_states() {
        let fills = Rc::new(RefCell::new(None));
        let fills_for_ui = Rc::clone(&fills);
        let mut harness = Harness::builder()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                configure_filter_select(ui);
                let visuals = ui.visuals();
                *fills_for_ui.borrow_mut() = Some((
                    visuals.widgets.inactive.weak_bg_fill,
                    visuals.widgets.hovered.weak_bg_fill,
                    visuals.widgets.active.weak_bg_fill,
                    visuals.widgets.open.weak_bg_fill,
                ));
            });
        harness.run();

        assert_eq!(
            *fills.borrow(),
            Some((
                egui::Color32::TRANSPARENT,
                crate::theme::BG_TERTIARY.gamma_multiply(0.32),
                crate::theme::BG_PRIMARY,
                crate::theme::BG_PRIMARY,
            ))
        );
    }

    #[test]
    fn frame_type_filter_menu_shows_every_option_compactly() {
        let log = FrameLog::default();
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        state.borrow_mut().filter_bar_open = true;
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 500.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        let filter_button = harness.get_by_label("报文类型筛选").rect();
        harness.get_by_label("报文类型筛选").click();
        harness.run();

        for option in ["所有类型", "CAN", "CAN FD", "错误帧"] {
            let _ = harness.get_by_label(option);
        }
        let last_option = harness.get_by_label("错误帧").rect();
        assert!(
            last_option.bottom() - filter_button.bottom() < 144.0,
            "all frame types should fit in the compact menu: button={filter_button:?}, last_option={last_option:?}"
        );
    }

    #[test]
    #[ignore = "manual N4b 100k-row egui table scroll benchmark"]
    fn benchmark_frame_table_scroll_p95_with_100k_rows() {
        let mut log = FrameLog::default();
        for index in 0..100_000 {
            log.append_test_row(frame(index as f64 * 0.01, 0x100));
        }
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        app_state.borrow_mut().settings.frame.highlight_changes = false;
        app_state.borrow_mut().settings.frame.auto_scroll = false;
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.hover_at(egui::Pos2::new(400.0, 400.0));
        harness.step();
        let mut frame_times_ms = Vec::with_capacity(100);
        for _ in 0..100 {
            let started = std::time::Instant::now();
            harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -56.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
            frame_times_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        frame_times_ms.sort_by(f64::total_cmp);
        let p95 = frame_times_ms[(frame_times_ms.len() * 95).div_ceil(100) - 1];
        println!("N4b 100k-row egui frame table scroll p95: {p95:.3}ms");
        assert!(
            p95 < 1000.0 / 55.0,
            "100k-row frame table scroll p95 {p95:.3}ms exceeds the 55fps budget"
        );
    }

    #[test]
    fn clearing_requires_a_second_click_within_the_confirmation_window() {
        let mut log = FrameLog::default();
        log.append_test_row(frame(1.0, 0x100));
        let session = SessionRuntime::default();
        let state = Rc::new(RefCell::new(FrameTableState::default()));
        let app_state = Rc::new(RefCell::new(AppState::default()));
        let state_for_ui = Rc::clone(&state);
        let app_state_for_ui = Rc::clone(&app_state);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                render(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut app_state_for_ui.borrow_mut(),
                    &log,
                    &session,
                    0,
                    None,
                );
            });

        harness.get_by_label("清空").click();
        harness.run();
        assert!(!state.borrow().clear_requested);
        harness.get_by_label("再次点击确认清空").click();
        harness.run();
        assert!(state.borrow().clear_requested);
    }

    fn signal(name: &str) -> canscope_app_core::DecodedSignal {
        canscope_app_core::DecodedSignal {
            name: name.into(),
            raw_value: 0,
            physical_value: 0.0,
            unit: String::new(),
            label: None,
            comment: None,
        }
    }

    fn frame(timestamp: f64, can_id: u32) -> FrameRow {
        FrameRow {
            frame: canscope_core::TraceRecord::Can(CanFrame {
                timestamp,
                bus_id: 0,
                can_id,
                is_extended: false,
                is_remote: false,
                is_fd: false,
                is_brs: false,
                is_error: false,
                is_tx: false,
                dlc: 0,
                data: [0; 64],
            }),
            message_name: None,
            time_origin: 0.0,
            start_time: None,
        }
    }

    #[test]
    fn copy_row_uses_selected_absolute_time_format() {
        let mut row = frame(0.1, 0x322);
        row.time_origin = 10.0;
        row.start_time = Some("2026-01-01T10:00:00".into());

        let copied = copy_row(&row, Some(0.05), FrameTimeFormat::Absolute, None);

        assert_eq!(copied.split('\t').next(), Some("2026-01-01 10:00:10.100"));
    }
}
