use egui::{CornerRadius, Rect, RichText, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use std::collections::{HashSet, VecDeque};

use canscope_app_core::{Event, PlaybackStatus, WorkMode};

use crate::logging::RuntimeLogFilter;
use crate::ui::components;

const SYSTEM_MEMORY_WARNING_BYTES: u64 = 1024 * 1024 * 1024;
const LOG_PANEL_MIN_HEIGHT: f32 = 150.0;
const LOG_PANEL_DEFAULT_HEIGHT: f32 = 280.0;

pub struct State {
    logs_open: bool,
    log_height: f32,
    log_search: String,
    log_level_filter: String,
    selected_log_id: Option<u64>,
    log_follow_latest: bool,
    log_clear_confirmation: bool,
    notifications_open: bool,
    notification_anchor: Option<Rect>,
    active_alerts: HashSet<&'static str>,
    notifications: VecDeque<Notification>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            logs_open: false,
            log_height: LOG_PANEL_DEFAULT_HEIGHT,
            log_search: String::new(),
            log_level_filter: "all".to_owned(),
            selected_log_id: None,
            log_follow_latest: true,
            log_clear_confirmation: false,
            notifications_open: false,
            notification_anchor: None,
            active_alerts: HashSet::new(),
            notifications: VecDeque::new(),
        }
    }
}

struct Notification {
    kind: &'static str,
    message: String,
    read: bool,
}

pub fn render(
    root: &mut Ui,
    state: &mut State,
    playback_state: PlaybackStatus,
    source_loaded: bool,
    work_mode: WorkMode,
    cache_usage_bytes: u64,
    cache_limit_bytes: u64,
    available_memory_bytes: Option<u64>,
    logs: &RuntimeLogFilter,
) -> Vec<Event> {
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    let cache_ratio = if cache_limit_bytes == 0 {
        0.0
    } else {
        cache_usage_bytes as f64 / cache_limit_bytes as f64
    };
    let low_system_memory =
        available_memory_bytes.is_some_and(|available| available < SYSTEM_MEMORY_WARNING_BYTES);
    let mut active_alerts = Vec::new();
    if cache_ratio >= 0.95 {
        active_alerts.push((
            "cache-critical",
            format!(
                "缓存占用已达上限附近：{} / {}",
                format_memory(cache_usage_bytes),
                format_memory(cache_limit_bytes)
            ),
        ));
    } else if cache_ratio >= 0.8 {
        active_alerts.push((
            "cache-warning",
            format!(
                "缓存占用较高：{} / {}",
                format_memory(cache_usage_bytes),
                format_memory(cache_limit_bytes)
            ),
        ));
    }
    if let Some(available) = available_memory_bytes
        && low_system_memory
    {
        active_alerts.push((
            "low-system-memory",
            format!(
                "系统可用内存较低：{}（低于 1 GB）",
                format_memory(available)
            ),
        ));
    }
    let active_alert_keys = active_alerts
        .iter()
        .map(|(key, _)| *key)
        .collect::<HashSet<_>>();
    for (key, message) in &active_alerts {
        if !state.active_alerts.contains(key) {
            state.notifications.push_back(Notification {
                kind: key,
                message: message.clone(),
                read: false,
            });
        }
    }
    state.active_alerts = active_alert_keys;
    while state.notifications.len() > 100 {
        state.notifications.pop_front();
    }
    let unread_count = state.notifications.iter().filter(|item| !item.read).count();
    let notification_label = if unread_count == 0 {
        "打开通知".to_owned()
    } else {
        format!("打开通知，{unread_count} 条未读")
    };

    egui::Panel::bottom("statusbar")
        .exact_size(24.0)
        .show(root, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, palette.bg_secondary);
            ui.horizontal(|ui| {
                if icon_button(
                    ui,
                    Lucide::Settings,
                    "打开设置",
                    palette.text_secondary,
                    false,
                )
                .clicked()
                {
                    events.push(Event::SettingsRequested);
                }
                ui.separator();
                let (mode_icon, mode_label, mode_tooltip) = match work_mode {
                    WorkMode::Offline => (
                        Lucide::WifiOff,
                        "离线分析",
                        "当前工作模式：离线分析。在线采集功能开发中",
                    ),
                    WorkMode::Online => (Lucide::Radio, "在线采集", "当前工作模式：在线采集"),
                };
                ui.horizontal(|ui| {
                    ui.add(components::icon_with_color(
                        mode_icon,
                        13.0,
                        palette.text_secondary,
                    ));
                    ui.label(
                        RichText::new(mode_label)
                            .font(crate::theme::sans_font(11.0, 400))
                            .color(palette.text_secondary),
                    );
                })
                .response
                .on_hover_text(mode_tooltip);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let notification_button = icon_button(
                        ui,
                        Lucide::Bell,
                        &notification_label,
                        palette.text_secondary,
                        unread_count > 0,
                    );
                    state.notification_anchor = Some(notification_button.rect);
                    if notification_button.clicked() {
                        state.notifications_open = !state.notifications_open;
                        state.logs_open = false;
                        if state.notifications_open {
                            for notification in &mut state.notifications {
                                notification.read = true;
                            }
                        }
                    }
                    if icon_button(
                        ui,
                        Lucide::FileText,
                        if state.logs_open {
                            "关闭日志"
                        } else {
                            "打开日志"
                        },
                        palette.text_secondary,
                        false,
                    )
                    .clicked()
                    {
                        state.logs_open = !state.logs_open;
                        state.notifications_open = false;
                    }
                    if source_loaded {
                        let (label, color) = match playback_state {
                            PlaybackStatus::Stopped => ("已停止", palette.text_secondary),
                            PlaybackStatus::Playing => ("播放中", palette.success),
                            PlaybackStatus::Paused => ("已暂停", palette.warning),
                        };
                        ui.colored_label(color, label);
                        ui.separator();
                    }

                    let cache_color = if cache_ratio >= 0.95 {
                        palette.error
                    } else if cache_ratio >= 0.8 {
                        palette.warning
                    } else {
                        palette.text_secondary
                    };
                    ui.colored_label(
                        cache_color,
                        format!(
                            "内存占用 {} / {}",
                            format_memory(cache_usage_bytes),
                            format_memory(cache_limit_bytes)
                        ),
                    )
                    .on_hover_text(format!(
                        "报文监控与曲线缓存估算占用 {}，上限 {}",
                        format_memory(cache_usage_bytes),
                        format_memory(cache_limit_bytes)
                    ));

                    if cache_ratio >= 0.95 {
                        ui.separator();
                        ui.colored_label(palette.error, "缓存接近上限");
                    } else if cache_ratio >= 0.8 {
                        ui.separator();
                        ui.colored_label(palette.warning, "缓存占用较高");
                    }

                    if low_system_memory {
                        ui.separator();
                        ui.colored_label(palette.warning, "系统可用内存偏低")
                            .on_hover_text(format!(
                                "系统可用内存 {}，低于 1 GB",
                                format_memory(available_memory_bytes.unwrap_or_default())
                            ));
                    } else if available_memory_bytes.is_none() {
                        ui.separator();
                        ui.colored_label(palette.text_secondary, "系统内存状态未知")
                            .on_hover_text("当前无法获取系统可用内存，暂不判断内存压力");
                    }
                });
            });
        });

    if state.logs_open {
        if render_log_panel(root, state, logs, palette) {
            events.push(Event::ExportRuntimeLogsRequested);
        }
    }

    if state.notifications_open {
        if let Some(anchor) = state.notification_anchor {
            let content_rect = root.ctx().content_rect();
            let popup_width = (content_rect.width() - 16.0).max(160.0).min(360.0);
            let popup_height = (content_rect.height() - 48.0).max(120.0).min(520.0);
            let mut dismissed_notification = None;
            let area = egui::Area::new(egui::Id::unique("notification-popover"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(egui::pos2(anchor.right(), anchor.top() - 8.0))
                .show(root.ctx(), |ui| {
                    ui.set_width(popup_width);
                    egui::Frame::new()
                        .fill(palette.bg_secondary)
                        .stroke(Stroke::new(1.0, palette.border))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::ZERO)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.strong("通知");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if icon_button(
                                            ui,
                                            Lucide::X,
                                            "关闭通知中心",
                                            palette.text_secondary,
                                            false,
                                        )
                                        .clicked()
                                        {
                                            state.notifications_open = false;
                                        }
                                        if icon_button(
                                            ui,
                                            Lucide::Trash,
                                            "清空通知",
                                            palette.text_secondary,
                                            false,
                                        )
                                        .clicked()
                                        {
                                            state.notifications.clear();
                                        }
                                    },
                                );
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(popup_height - 70.0)
                                .show(ui, |ui| {
                                    if state.notifications.is_empty() {
                                        ui.vertical_centered(|ui| {
                                            ui.add_space(20.0);
                                            ui.colored_label(palette.text_secondary, "没有通知");
                                            ui.add_space(20.0);
                                        });
                                    } else {
                                        for index in (0..state.notifications.len()).rev() {
                                            let notification = &state.notifications[index];
                                            let (kind_label, color) = notification_style(
                                                notification.kind,
                                                notification.read,
                                                palette,
                                            );
                                            egui::Frame::new()
                                                .fill(if notification.read {
                                                    palette.bg_secondary
                                                } else {
                                                    palette.bg_tertiary
                                                })
                                                .inner_margin(egui::Margin {
                                                    left: 12,
                                                    right: 4,
                                                    top: 8,
                                                    bottom: 8,
                                                })
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.colored_label(color, kind_label);
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if icon_button(
                                                                    ui,
                                                                    Lucide::X,
                                                                    "移除此通知",
                                                                    palette.text_secondary,
                                                                    false,
                                                                )
                                                                .clicked()
                                                                {
                                                                    dismissed_notification =
                                                                        Some(index);
                                                                }
                                                            },
                                                        );
                                                    });
                                                    ui.label(&notification.message);
                                                });
                                            ui.separator();
                                        }
                                    }
                                });
                            ui.separator();
                            let unread_count = state
                                .notifications
                                .iter()
                                .filter(|notification| !notification.read)
                                .count();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(10.0);
                                    ui.colored_label(
                                        palette.text_secondary,
                                        if unread_count == 0 {
                                            "通知已读".to_owned()
                                        } else {
                                            format!("{unread_count} 条未读")
                                        },
                                    );
                                },
                            );
                        });
                });
            if let Some(index) = dismissed_notification {
                state.notifications.remove(index);
            }
            if root.ctx().input(|input| input.pointer.primary_clicked())
                && let Some(pointer) = root.ctx().input(|input| input.pointer.latest_pos())
                && !anchor.contains(pointer)
                && !area.response.rect.contains(pointer)
            {
                state.notifications_open = false;
            }
            if root
                .ctx()
                .input(|input| input.key_pressed(egui::Key::Escape))
            {
                state.notifications_open = false;
            }
        }
    }

    events
}

fn render_log_panel(
    root: &mut Ui,
    state: &mut State,
    logs: &RuntimeLogFilter,
    palette: &crate::theme::Palette,
) -> bool {
    let entries = logs.entries();
    let time_format = logs.time_format();
    let relative_origin_ms = entries
        .first()
        .map(|entry| entry.timestamp_ms)
        .unwrap_or_default();
    let mut level_counts = [0usize; 5];
    for entry in &entries {
        let index = match entry.level.as_str() {
            "error" => Some(0),
            "warn" => Some(1),
            "info" => Some(2),
            "debug" => Some(3),
            "trace" => Some(4),
            _ => None,
        };
        if let Some(index) = index {
            level_counts[index] += 1;
        }
    }
    let search = state.log_search.trim().to_ascii_lowercase();
    let filtered_entries = entries
        .iter()
        .filter(|entry| {
            (state.log_level_filter == "all" || entry.level == state.log_level_filter)
                && (search.is_empty()
                    || entry.target.to_ascii_lowercase().contains(&search)
                    || entry.message.to_ascii_lowercase().contains(&search)
                    || entry.details.to_ascii_lowercase().contains(&search))
        })
        .collect::<Vec<_>>();
    let selected_id = state
        .selected_log_id
        .filter(|id| filtered_entries.iter().any(|entry| entry.id == *id))
        .or_else(|| filtered_entries.last().map(|entry| entry.id));
    state.selected_log_id = selected_id;

    let max_height = (root.ctx().content_rect().height() * 0.65).max(LOG_PANEL_MIN_HEIGHT);
    state.log_height = state.log_height.clamp(LOG_PANEL_MIN_HEIGHT, max_height);
    if state.log_clear_confirmation
        && root
            .ctx()
            .input(|input| input.key_pressed(egui::Key::Escape))
    {
        state.log_clear_confirmation = false;
    }
    let mut export_requested = false;
    egui::Panel::bottom("runtime-log-panel")
        .exact_size(state.log_height)
        .show(root, |ui| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
            ui.painter().line_segment(
                [rect.left_top(), rect.right_top()],
                Stroke::new(1.0, palette.border),
            );
            let resize_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 6.0));
            let resize = ui.interact(
                resize_rect,
                ui.make_persistent_id("runtime-log-panel-resize"),
                Sense::drag(),
            );
            if resize.hovered() || resize.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resize.dragged() {
                state.log_height = (state.log_height - resize.drag_delta().y)
                    .clamp(LOG_PANEL_MIN_HEIGHT, max_height);
                ui.ctx().request_repaint();
            }
            ui.painter().line_segment(
                [
                    egui::pos2(rect.center().x - 18.0, rect.top() + 3.0),
                    egui::pos2(rect.center().x + 18.0, rect.top() + 3.0),
                ],
                Stroke::new(if resize.hovered() { 2.0 } else { 1.0 }, palette.border),
            );
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.strong("运行日志");
                ui.colored_label(
                    palette.text_secondary,
                    format!(
                        "{} / {} 条（上限 {}）",
                        filtered_entries.len(),
                        entries.len(),
                        logs.max_rows()
                    ),
                );
                if ui.available_width() > 900.0 {
                    for (label, count, level) in [
                        ("错", level_counts[0], "error"),
                        ("警", level_counts[1], "warn"),
                        ("信", level_counts[2], "info"),
                        ("调", level_counts[3], "debug"),
                        ("迹", level_counts[4], "trace"),
                    ] {
                        ui.colored_label(
                            log_level_color(level, palette),
                            format!("{label} {count}"),
                        );
                    }
                }
                ui.add_sized(
                    [190.0, 24.0],
                    egui::TextEdit::singleline(&mut state.log_search).hint_text("搜索来源或内容"),
                );
                egui::ComboBox::from_label("日志等级")
                    .selected_text(log_level_name(&state.log_level_filter))
                    .width(100.0)
                    .show_ui(ui, |ui| {
                        for level in ["all", "error", "warn", "info", "debug", "trace"] {
                            ui.selectable_value(
                                &mut state.log_level_filter,
                                level.to_owned(),
                                log_level_name(level),
                            );
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Lucide::X, "关闭日志", palette.text_secondary, false)
                        .clicked()
                    {
                        state.logs_open = false;
                    }
                    if state.log_clear_confirmation {
                        if ui.button("确认清空").clicked() {
                            logs.clear();
                            state.selected_log_id = None;
                            state.log_clear_confirmation = false;
                        }
                        if ui.button("取消").clicked() {
                            state.log_clear_confirmation = false;
                        }
                    } else if ui.button("清空").clicked() {
                        state.log_clear_confirmation = true;
                    }
                    if ui.button("导出 CSV").clicked() {
                        export_requested = true;
                    }
                    if ui
                        .selectable_label(state.log_follow_latest, "跟随最新")
                        .clicked()
                    {
                        state.log_follow_latest = !state.log_follow_latest;
                    }
                });
            });
            ui.separator();

            let body_rect = ui.available_rect_before_wrap();
            let detail_width = if body_rect.width() > 720.0 {
                300.0
            } else {
                0.0
            };
            let list_rect = Rect::from_min_max(
                body_rect.min,
                egui::pos2(body_rect.right() - detail_width, body_rect.bottom()),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |list_ui| {
                if filtered_entries.is_empty() {
                    list_ui.centered_and_justified(|ui| {
                        ui.colored_label(
                            palette.text_secondary,
                            if entries.is_empty() {
                                "暂无日志"
                            } else {
                                "没有符合条件的日志"
                            },
                        );
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("runtime-log-list")
                        .stick_to_bottom(state.log_follow_latest)
                        .show_rows(list_ui, 24.0, filtered_entries.len(), |ui, row_range| {
                            for index in row_range {
                                let entry = filtered_entries[index];
                                let selected = Some(entry.id) == state.selected_log_id;
                                let (row_rect, response) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 24.0),
                                    Sense::click(),
                                );
                                let row_fill = if selected {
                                    palette.bg_tertiary
                                } else if response.hovered() {
                                    palette.bg_tertiary
                                } else {
                                    palette.bg_secondary
                                };
                                ui.painter().rect_filled(row_rect, 0.0, row_fill);
                                if response.clicked() {
                                    state.selected_log_id = Some(entry.id);
                                    state.log_follow_latest = false;
                                }
                                ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .max_rect(row_rect.shrink2(Vec2::new(8.0, 2.0))),
                                    |row_ui| {
                                        row_ui.horizontal(|ui| {
                                            ui.add_sized(
                                                [150.0, 20.0],
                                                egui::Label::new(
                                                    egui::RichText::new(format_log_timestamp(
                                                        entry.timestamp_ms,
                                                        relative_origin_ms,
                                                        &time_format,
                                                    ))
                                                    .font(crate::theme::mono_font(11.0, 400))
                                                    .color(palette.text_secondary),
                                                ),
                                            );
                                            ui.add_sized(
                                                [54.0, 20.0],
                                                egui::Label::new(
                                                    egui::RichText::new(log_level_name(
                                                        &entry.level,
                                                    ))
                                                    .color(log_level_color(&entry.level, palette)),
                                                ),
                                            );
                                            ui.add_sized(
                                                [140.0, 20.0],
                                                egui::Label::new(
                                                    egui::RichText::new(&entry.target)
                                                        .color(palette.text_secondary),
                                                ),
                                            );
                                            ui.add(
                                                egui::Label::new(format!(
                                                    "{} {}",
                                                    entry.message, entry.details
                                                ))
                                                .truncate(),
                                            );
                                        });
                                    },
                                );
                            }
                        });
                }
            });
            if detail_width > 0.0 {
                let detail_rect = Rect::from_min_max(
                    egui::pos2(body_rect.right() - detail_width, body_rect.top()),
                    body_rect.right_bottom(),
                );
                ui.painter().line_segment(
                    [detail_rect.left_top(), detail_rect.left_bottom()],
                    Stroke::new(1.0, palette.border),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(detail_rect.shrink2(Vec2::splat(10.0))),
                    |detail_ui| {
                        if let Some(entry) =
                            selected_id.and_then(|id| entries.iter().find(|entry| entry.id == id))
                        {
                            detail_ui.strong(log_level_name(&entry.level));
                            detail_ui.label(&entry.target);
                            detail_ui.separator();
                            detail_ui.label(&entry.message);
                            if !entry.details.is_empty() {
                                detail_ui.separator();
                                detail_ui.label(&entry.details);
                            }
                        } else {
                            detail_ui.colored_label(palette.text_secondary, "选择一条日志查看详情");
                        }
                    },
                );
            }
        });
    export_requested
}

fn log_level_name(level: &str) -> &'static str {
    match level {
        "all" => "全部等级",
        "error" => "错误",
        "warn" => "警告",
        "info" => "信息",
        "debug" => "调试",
        "trace" => "跟踪",
        _ => "其他",
    }
}

fn log_level_color(level: &str, palette: &crate::theme::Palette) -> egui::Color32 {
    match level {
        "error" => palette.error,
        "warn" => palette.warning,
        _ => palette.text_secondary,
    }
}

fn format_log_timestamp(timestamp_ms: u64, base_ms: u64, format: &str) -> String {
    if format == "relative" {
        let elapsed_ms = timestamp_ms.saturating_sub(base_ms);
        let total_seconds = elapsed_ms / 1000;
        return format!(
            "{:02}:{:02}:{:02}.{:03}",
            total_seconds / 3600,
            total_seconds / 60 % 60,
            total_seconds % 60,
            elapsed_ms % 1000
        );
    }
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(timestamp_ms.min(i64::MAX as u64) as i64)
        .single()
        .map(|timestamp| timestamp.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "-".to_owned())
}

fn icon_button(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    color: egui::Color32,
    badge: bool,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), palette.bg_tertiary);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(3),
            Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    ui.put(
        Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
        components::icon_with_color(icon, 14.0, color),
    );
    if badge {
        ui.painter()
            .circle_filled(rect.right_bottom() - Vec2::splat(4.0), 2.5, palette.warning);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label)
}

fn notification_style(
    kind: &str,
    read: bool,
    palette: &crate::theme::Palette,
) -> (&'static str, egui::Color32) {
    let (label, color) = match kind {
        "cache-critical" => ("严重错误 · 缓存", palette.error),
        "cache-warning" => ("警告 · 缓存", palette.warning),
        "low-system-memory" => ("警告 · 系统", palette.warning),
        _ => ("信息", palette.text_secondary),
    };
    (label, if read { palette.text_secondary } else { color })
}

fn format_memory(bytes: u64) -> String {
    const GB: u64 = 1024 * 1024 * 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else {
        format!("{} MB", bytes.div_ceil(MB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::LogSettings;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::Cell;
    use tracing_subscriber::prelude::*;

    fn add_test_logs(logs: &RuntimeLogFilter) {
        logs.update(&LogSettings::default());
        tracing::dispatcher::with_default(
            &tracing::Dispatch::new(tracing_subscriber::registry().with(logs.clone())),
            || {
                tracing::info!("needle message");
                tracing::warn!("other message");
            },
        );
    }

    #[test]
    fn settings_button_requests_settings() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                WorkMode::Offline,
                0,
                512 * 1024 * 1024,
                Some(4 * 1024 * 1024 * 1024),
                &logs,
            ));
        });

        harness.get_by_label("打开设置").click();
        harness.run();

        assert!(events.borrow().contains(&Event::SettingsRequested));
    }

    #[test]
    fn statusbar_shows_offline_work_mode() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                WorkMode::Offline,
                0,
                512 * 1024 * 1024,
                Some(4 * 1024 * 1024 * 1024),
                &logs,
            );
        });

        harness.get_by_label("离线分析");
    }

    #[test]
    fn notification_button_opens_alert_center() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Paused,
                true,
                WorkMode::Offline,
                450 * 1024 * 1024,
                512 * 1024 * 1024,
                Some(512 * 1024 * 1024),
                &logs,
            );
        });

        let bell_rect = harness.get_by_label("打开通知，2 条未读").rect();
        harness.get_by_label("打开通知，2 条未读").click();
        harness.run();

        assert!(state.borrow().notifications_open);
        assert_eq!(state.borrow().notifications.len(), 2);
        assert!(
            state
                .borrow()
                .notifications
                .iter()
                .all(|notification| notification.read)
        );
        assert!(harness.query_by_label("缓存占用较高").is_some());
        assert!(harness.query_by_label("系统可用内存偏低").is_some());
        assert!(harness.query_by_label("清空通知").is_some());
        assert!(harness.query_by_label("关闭通知中心").is_some());
        assert!(harness.query_by_label("通知已读").is_some());

        let clear_rect = harness.get_by_label("清空通知").rect();
        assert!(clear_rect.bottom() <= bell_rect.top());
    }

    #[test]
    fn unavailable_memory_sample_does_not_create_low_memory_warning() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State::default());
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                WorkMode::Offline,
                0,
                512 * 1024 * 1024,
                None,
                &logs,
            );
        });

        assert!(harness.query_by_label("系统内存状态未知").is_some());
        assert!(harness.query_by_label("系统可用内存偏低").is_none());
        assert!(state.borrow().notifications.is_empty());
    }

    #[test]
    fn log_panel_filters_entries_and_reserves_workspace_height() {
        let logs = RuntimeLogFilter::default();
        add_test_logs(&logs);
        let state = std::cell::RefCell::new(State {
            logs_open: true,
            log_search: "needle".to_owned(),
            ..State::default()
        });
        let remaining_height = Cell::new(0.0);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                WorkMode::Offline,
                0,
                512 * 1024 * 1024,
                Some(4 * 1024 * 1024 * 1024),
                &logs,
            );
            remaining_height.set(ui.available_height());
        });

        assert!(harness.query_by_label("needle message").is_some());
        assert!(harness.query_by_label("other message").is_none());
        assert!(remaining_height.get() < 350.0);

        state.borrow_mut().log_search.clear();
        state.borrow_mut().log_level_filter = "warn".to_owned();
        harness.run();
        assert!(harness.query_by_label("needle message").is_none());
        assert!(harness.query_by_label("other message").is_some());

        harness.get_by_label("清空").click();
        harness.run();
        harness.get_by_label("确认清空").click();
        harness.run();
        assert!(harness.query_by_label("暂无日志").is_some());

        state.borrow_mut().logs_open = false;
        harness.run();
        assert!(remaining_height.get() > 350.0);
    }

    #[test]
    fn log_panel_export_button_requests_csv_export() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(State {
            logs_open: true,
            ..State::default()
        });
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events.borrow_mut().extend(render(
                ui,
                &mut state.borrow_mut(),
                PlaybackStatus::Stopped,
                false,
                WorkMode::Offline,
                0,
                512 * 1024 * 1024,
                Some(4 * 1024 * 1024 * 1024),
                &logs,
            ));
        });

        harness.get_by_label("导出 CSV").click();
        harness.run();

        assert!(events.borrow().contains(&Event::ExportRuntimeLogsRequested));
    }
}
