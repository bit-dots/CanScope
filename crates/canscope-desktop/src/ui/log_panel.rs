use egui::{Rect, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;

use crate::logging::RuntimeLogFilter;
use crate::theme::Palette;
use crate::ui::components;

const LOG_PANEL_MIN_HEIGHT: f32 = 150.0;
const LOG_PANEL_DEFAULT_HEIGHT: f32 = 280.0;

pub struct LogPanelState {
    pub open: bool,
    pub height: f32,
    pub search: String,
    pub level_filter: String,
    pub selected_log_id: Option<u64>,
    pub follow_latest: bool,
    pub clear_confirmation: bool,
}

impl Default for LogPanelState {
    fn default() -> Self {
        Self {
            open: false,
            height: LOG_PANEL_DEFAULT_HEIGHT,
            search: String::new(),
            level_filter: "all".to_owned(),
            selected_log_id: None,
            follow_latest: true,
            clear_confirmation: false,
        }
    }
}

pub fn render(
    root: &mut Ui,
    state: &mut LogPanelState,
    logs: &RuntimeLogFilter,
    palette: &Palette,
    workspace_rect: Rect,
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
    let search = state.search.trim().to_ascii_lowercase();
    let filtered_entries = entries
        .iter()
        .filter(|entry| {
            (state.level_filter == "all" || entry.level == state.level_filter)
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

    let max_height = ((root.ctx().content_rect().height() * 0.65).max(LOG_PANEL_MIN_HEIGHT))
        .min(workspace_rect.height());
    let min_height = LOG_PANEL_MIN_HEIGHT.min(max_height);
    state.height = state.height.clamp(min_height, max_height);
    let panel_rect = overlay_rect(workspace_rect, state.height);
    if state.clear_confirmation
        && root
            .ctx()
            .input(|input| input.key_pressed(egui::Key::Escape))
    {
        state.clear_confirmation = false;
    }
    let mut export_requested = false;
    egui::Area::new(egui::Id::unique("runtime-log-panel-overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(panel_rect.min)
        .default_size(panel_rect.size())
        .constrain(false)
        .show(root.ctx(), |ui| {
            ui.set_min_size(panel_rect.size());
            ui.set_max_size(panel_rect.size());
            ui.set_clip_rect(panel_rect);
            let rect = panel_rect;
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
                state.height = (state.height - resize.drag_delta().y).clamp(min_height, max_height);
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
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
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
                        egui::TextEdit::singleline(&mut state.search).hint_text("搜索来源或内容"),
                    );
                    egui::ComboBox::from_label("日志等级")
                        .selected_text(log_level_name(&state.level_filter))
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for level in ["all", "error", "warn", "info", "debug", "trace"] {
                                ui.selectable_value(
                                    &mut state.level_filter,
                                    level.to_owned(),
                                    log_level_name(level),
                                );
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if components::statusbar_icon_button(
                            ui,
                            Lucide::X,
                            "关闭日志",
                            palette.text_secondary,
                            false,
                        )
                        .clicked()
                        {
                            state.open = false;
                        }
                        if state.clear_confirmation {
                            if ui.button("确认清空").clicked() {
                                logs.clear();
                                state.selected_log_id = None;
                                state.clear_confirmation = false;
                            }
                            if ui.button("取消").clicked() {
                                state.clear_confirmation = false;
                            }
                        } else if ui.button("清空").clicked() {
                            state.clear_confirmation = true;
                        }
                        if ui.button("导出 CSV").clicked() {
                            export_requested = true;
                        }
                        if ui
                            .selectable_label(state.follow_latest, "跟随最新")
                            .clicked()
                        {
                            state.follow_latest = !state.follow_latest;
                        }
                    });
                },
            );
            ui.separator();

            let body_size = ui.available_size();
            let detail_width = if body_size.x > 720.0 { 300.0 } else { 0.0 };
            ui.allocate_ui_with_layout(
                body_size,
                egui::Layout::left_to_right(egui::Align::Min),
                |body_ui| {
                    let body_rect = body_ui.max_rect();
                    let body_height = body_size.y;
                    let divider_spacing = if detail_width > 0.0 {
                        body_ui.spacing().item_spacing.x
                    } else {
                        0.0
                    };
                    let list_width = body_ui.available_width() - detail_width - divider_spacing;
                    body_ui.allocate_ui_with_layout(
                        Vec2::new(list_width, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |list_ui| {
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
                                    .stick_to_bottom(state.follow_latest)
                                    .show_rows(
                                        list_ui,
                                        24.0,
                                        filtered_entries.len(),
                                        |ui, row_range| {
                                            for index in row_range {
                                                let entry = filtered_entries[index];
                                                let selected =
                                                    Some(entry.id) == state.selected_log_id;
                                                let (row_rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(ui.available_width(), 24.0),
                                                    Sense::hover(),
                                                );
                                                let row_fill = if selected {
                                                    palette.bg_tertiary
                                                } else if ui.rect_contains_pointer(row_rect) {
                                                    palette.bg_tertiary
                                                } else {
                                                    palette.bg_secondary
                                                };
                                                ui.painter().rect_filled(row_rect, 0.0, row_fill);
                                                ui.scope_builder(
                                                    egui::UiBuilder::new().max_rect(
                                                        row_rect.shrink2(Vec2::new(8.0, 2.0)),
                                                    ),
                                                    |row_ui| {
                                                        row_ui.horizontal(|ui| {
                                                            ui.add_sized(
                                                                [150.0, 20.0],
                                                                egui::Label::new(
                                                                    egui::RichText::new(
                                                                        format_log_timestamp(
                                                                            entry.timestamp_ms,
                                                                            relative_origin_ms,
                                                                            &time_format,
                                                                        ),
                                                                    )
                                                                    .font(crate::theme::mono_font(
                                                                        11.0, 400,
                                                                    ))
                                                                    .color(palette.text_secondary),
                                                                ),
                                                            );
                                                            ui.add_sized(
                                                                [54.0, 20.0],
                                                                egui::Label::new(
                                                                    egui::RichText::new(
                                                                        log_level_name(
                                                                            &entry.level,
                                                                        ),
                                                                    )
                                                                    .color(log_level_color(
                                                                        &entry.level,
                                                                        palette,
                                                                    )),
                                                                ),
                                                            );
                                                            ui.add_sized(
                                                                [140.0, 20.0],
                                                                egui::Label::new(
                                                                    egui::RichText::new(
                                                                        &entry.target,
                                                                    )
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
                                                let response = ui.interact(
                                                    row_rect,
                                                    ui.make_persistent_id((
                                                        "runtime-log-row",
                                                        entry.id,
                                                    )),
                                                    Sense::click(),
                                                );
                                                if response.clicked() {
                                                    state.selected_log_id = Some(entry.id);
                                                    state.follow_latest = false;
                                                }
                                                if ui.rect_contains_pointer(row_rect) {
                                                    // Keep text selectable while using the list's default cursor.
                                                    ui.ctx()
                                                        .set_cursor_icon(egui::CursorIcon::Default);
                                                }
                                            }
                                        },
                                    );
                            }
                        },
                    );
                    if detail_width > 0.0 {
                        let divider_x = body_rect.right() - detail_width - divider_spacing * 0.5;
                        body_ui.painter().vline(
                            divider_x,
                            body_rect.y_range(),
                            Stroke::new(1.0, palette.border),
                        );
                        body_ui.allocate_ui_with_layout(
                            Vec2::new(detail_width, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |detail_ui| {
                                egui::Frame::NONE
                                    .inner_margin(10.0)
                                    .show(detail_ui, |detail_ui| {
                                        if let Some(entry) = selected_id.and_then(|id| {
                                            entries.iter().find(|entry| entry.id == id)
                                        }) {
                                            detail_ui.strong(log_level_name(&entry.level));
                                            detail_ui.label(&entry.target);
                                            detail_ui.separator();
                                            detail_ui.label(&entry.message);
                                            if !entry.details.is_empty() {
                                                detail_ui.separator();
                                                detail_ui.label(&entry.details);
                                            }
                                        } else {
                                            detail_ui.colored_label(
                                                palette.text_secondary,
                                                "选择一条日志查看详情",
                                            );
                                        }
                                    });
                            },
                        );
                    }
                },
            );
        });
    export_requested
}

fn overlay_rect(workspace_rect: Rect, height: f32) -> Rect {
    let height = height.min(workspace_rect.height());
    Rect::from_min_size(
        egui::pos2(workspace_rect.left(), workspace_rect.bottom() - height),
        Vec2::new(workspace_rect.width(), height),
    )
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

fn log_level_color(level: &str, palette: &Palette) -> egui::Color32 {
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

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::{Event, LogSettings};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::Cell;
    use tracing_subscriber::prelude::*;

    fn render_if_open(root: &mut Ui, state: &mut LogPanelState, logs: &RuntimeLogFilter) -> bool {
        if !state.open {
            return false;
        }
        let palette = crate::theme::palette(root.ctx());
        let workspace_rect = root.available_rect_before_wrap();
        render(root, state, logs, &palette, workspace_rect)
    }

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
    fn log_panel_filters_entries_without_reserving_workspace_height() {
        let logs = RuntimeLogFilter::default();
        add_test_logs(&logs);
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            search: "needle".to_owned(),
            ..LogPanelState::default()
        });
        let initial_height = Cell::new(0.0);
        let remaining_height = Cell::new(0.0);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            initial_height.set(ui.available_height());
            render_if_open(ui, &mut state.borrow_mut(), &logs);
            remaining_height.set(ui.available_height());
        });

        assert!(harness.query_by_label("needle message").is_some());
        assert!(harness.query_by_label("other message").is_none());
        assert!(
            harness.get_by_label("needle message").rect().top()
                >= harness.get_by_label("运行日志").rect().bottom()
        );
        assert!(
            (remaining_height.get() - initial_height.get()).abs() < 1.0,
            "opening the log overlay must not change workspace height"
        );

        state.borrow_mut().search.clear();
        state.borrow_mut().level_filter = "warn".to_owned();
        state.borrow_mut().height = 420.0;
        harness.run();
        assert!(harness.query_by_label("needle message").is_none());
        assert!(harness.query_by_label("other message").is_some());
        assert!((remaining_height.get() - initial_height.get()).abs() < 1.0);

        harness.get_by_label("清空").click();
        harness.run();
        harness.get_by_label("确认清空").click();
        harness.run();
        assert!(harness.query_by_label("暂无日志").is_some());

        state.borrow_mut().open = false;
        harness.run();
        assert!((remaining_height.get() - initial_height.get()).abs() < 1.0);
    }

    #[test]
    fn log_panel_header_stays_above_many_scrolling_rows() {
        let logs = RuntimeLogFilter::default();
        logs.update(&LogSettings::default());
        tracing::dispatcher::with_default(
            &tracing::Dispatch::new(tracing_subscriber::registry().with(logs.clone())),
            || {
                for index in 0..128 {
                    tracing::info!("bulk row {index}");
                }
            },
        );
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            ..LogPanelState::default()
        });
        let harness = Harness::builder()
            .with_size([1152.0, 768.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_if_open(ui, &mut state.borrow_mut(), &logs);
            });

        let header_rect = harness.get_by_label("运行日志").rect();
        let latest_row_rect = harness.get_by_label("bulk row 127").rect();
        assert!(latest_row_rect.top() >= header_rect.bottom());
        assert!(harness.query_by_label("导出 CSV").is_some());
    }

    #[test]
    fn clicking_log_row_text_selects_that_entry() {
        let logs = RuntimeLogFilter::default();
        add_test_logs(&logs);
        let target_id = logs
            .entries()
            .into_iter()
            .find(|entry| entry.message == "needle message")
            .unwrap()
            .id;
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            ..LogPanelState::default()
        });
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_if_open(ui, &mut state.borrow_mut(), &logs);
        });

        harness.get_by_label("needle message ").click();
        harness.run();

        assert_eq!(state.borrow().selected_log_id, Some(target_id));
        assert!(!state.borrow().follow_latest);
    }

    #[test]
    fn hovering_log_row_text_keeps_default_cursor() {
        let logs = RuntimeLogFilter::default();
        add_test_logs(&logs);
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            ..LogPanelState::default()
        });
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_if_open(ui, &mut state.borrow_mut(), &logs);
        });

        harness.get_by_label("needle message ").hover();
        harness.run();

        assert_eq!(
            harness.ctx.output(|output| output.cursor_icon),
            egui::CursorIcon::Default
        );
    }

    #[test]
    fn log_panel_overlay_stays_above_workspace_windows() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            ..LogPanelState::default()
        });
        let header_layer = Cell::new(None);
        let harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let workspace_rect = ui.available_rect_before_wrap();
            let panel_rect = overlay_rect(workspace_rect, state.borrow().height);
            egui::Area::new(egui::Id::unique(("test-workspace-panel", 3)))
                .order(egui::Order::Middle)
                .fixed_pos(panel_rect.min)
                .default_size([320.0, 48.0])
                .constrain(false)
                .show(ui.ctx(), |ui| {
                    ui.allocate_exact_size([320.0, 48.0].into(), Sense::hover());
                });
            let palette = crate::theme::palette(ui.ctx());
            render(ui, &mut state.borrow_mut(), &logs, &palette, workspace_rect);
            header_layer.set(
                ui.ctx()
                    .layer_id_at(egui::pos2(panel_rect.center().x, panel_rect.top() + 20.0)),
            );
        });

        assert!(harness.query_by_label("运行日志").is_some());
        assert_eq!(
            header_layer.get(),
            Some(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("runtime-log-panel-overlay")
            ))
        );
    }

    #[test]
    fn log_panel_export_button_requests_csv_export() {
        let logs = RuntimeLogFilter::default();
        let state = std::cell::RefCell::new(LogPanelState {
            open: true,
            ..LogPanelState::default()
        });
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            if render_if_open(ui, &mut state.borrow_mut(), &logs) {
                events.borrow_mut().push(Event::ExportRuntimeLogsRequested);
            }
        });

        harness.get_by_label("导出 CSV").click();
        harness.run();

        assert!(events.borrow().contains(&Event::ExportRuntimeLogsRequested));
    }
}
