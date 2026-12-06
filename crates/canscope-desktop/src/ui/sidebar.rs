use std::collections::BTreeSet;

use crate::data::client::{ChartDataClient, SignalSummary};
use crate::theme::{
    ACCENT, BG_SECONDARY, BG_TERTIARY, BORDER, ERROR, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    mono_font, sans_font, signal_color,
};
use crate::ui::components;
use canscope_app_core::{AppState, ChartSignalRef, Command, DbcSignalGroup, Event, PanelKind};
use egui::Ui;
use egui_lucide::Lucide;

const SIGNAL_SUMMARY_REFRESH_SECONDS: f64 = 0.1;

#[derive(Default)]
pub struct SidebarState {
    add_signal_dialog: bool,
    search: String,
    selected: BTreeSet<canscope_chartdata::SeriesKey>,
    range_anchor: Option<canscope_chartdata::SeriesKey>,
    summary_cache: Option<SignalSummaryCache>,
}

impl SidebarState {
    pub(crate) fn open_add_signal_dialog(&mut self) {
        self.add_signal_dialog = true;
        self.search.clear();
        self.selected.clear();
        self.range_anchor = None;
    }
}

struct SignalSummaryCache {
    keys: Vec<canscope_chartdata::SeriesKey>,
    cursor_active: bool,
    refreshed_at: f64,
    result: Result<Vec<SignalSummary>, String>,
}

impl SignalSummaryCache {
    fn needs_refresh(
        &self,
        keys: &[canscope_chartdata::SeriesKey],
        cursor_active: bool,
        now: f64,
    ) -> bool {
        self.keys != keys
            || self.cursor_active != cursor_active
            || now - self.refreshed_at >= SIGNAL_SUMMARY_REFRESH_SECONDS
    }
}

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    sidebar_state: &mut SidebarState,
    signals: &[ChartSignalRef],
    available_signal_groups: &[DbcSignalGroup],
    chart_client: &ChartDataClient,
    latest: f64,
) -> Vec<Event> {
    let mut events = Vec::new();
    if !state.ui.sidebar_visible {
        if sidebar_state.add_signal_dialog {
            render_add_signal_dialog(
                root,
                state,
                sidebar_state,
                available_signal_groups,
                &mut events,
            );
        }
        return events;
    }

    egui::Frame::new()
        .fill(crate::theme::BG_SECONDARY)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("信号")
                        .font(sans_font(11.0, 600))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(BG_TERTIARY)
                        .corner_radius(egui::CornerRadius::same(3))
                        .inner_margin(egui::Margin::symmetric(5, 0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(signals.len().to_string())
                                    .font(mono_font(10.0, 400))
                                    .color(TEXT_SECONDARY),
                            );
                        });
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().show_rows(ui, 44.0, signals.len(), |ui, rows| {
                let row_start = rows.start;
                let keys: Vec<_> = rows
                    .clone()
                    .filter_map(|index| signals.get(index).map(|signal| signal.key.clone()))
                    .collect();
                let range = state
                    .chart
                    .as_ref()
                    .map_or((0.0, latest), |chart| chart.view.x_range(latest));
                let cursor = state.chart.as_ref().and_then(|chart| chart.view.cursor);
                let now = ui.input(|input| input.time);
                let refresh_summaries = sidebar_state
                    .summary_cache
                    .as_ref()
                    .is_none_or(|cache| cache.needs_refresh(&keys, cursor.is_some(), now));
                if refresh_summaries {
                    let result = chart_client
                        .signal_summaries(&keys, range.0, range.1, cursor.unwrap_or(latest))
                        .map_err(|error| format!("{error:?}"));
                    sidebar_state.summary_cache = Some(SignalSummaryCache {
                        keys: keys.clone(),
                        cursor_active: cursor.is_some(),
                        refreshed_at: now,
                        result,
                    });
                }
                let summaries = sidebar_state
                    .summary_cache
                    .as_ref()
                    .map(|cache| &cache.result);
                for index in rows {
                    let signal = &signals[index];
                    let visible = state
                        .chart
                        .as_ref()
                        .is_some_and(|chart| chart.visible.contains(&signal.key));
                    let selected = state.chart.as_ref().is_some_and(|chart| {
                        chart.view.primary_signal.as_ref() == Some(&signal.key)
                    });
                    let (row_rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 44.0),
                        egui::Sense::hover(),
                    );
                    let row_response = ui.interact(
                        row_rect,
                        ui.make_persistent_id(("chart-signal-row", &signal.key)),
                        egui::Sense::click(),
                    );
                    let row_fill = if selected {
                        BG_SECONDARY + ACCENT.linear_multiply(0.2)
                    } else if row_response.hovered() {
                        BG_TERTIARY
                    } else {
                        BG_SECONDARY
                    };
                    ui.painter().rect_filled(row_rect, 0.0, row_fill);
                    ui.painter().line_segment(
                        [row_rect.left_bottom(), row_rect.right_bottom()],
                        egui::Stroke::new(1.0, BORDER),
                    );
                    if selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                row_rect.left_top(),
                                egui::vec2(3.0, row_rect.height()),
                            ),
                            0.0,
                            ACCENT,
                        );
                    }
                    if row_response.clicked()
                        && let Some(panel_id) = state
                            .panels
                            .iter()
                            .find(|panel| panel.kind == PanelKind::Chart)
                            .map(|panel| panel.id)
                    {
                        state.apply(Command::SetPrimarySignal {
                            panel: panel_id,
                            key: signal.key.clone(),
                        });
                    }

                    let inner = row_rect.shrink2(egui::vec2(8.0, 4.0));
                    let main_rect =
                        egui::Rect::from_min_size(inner.min, egui::vec2(inner.width(), 18.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(main_rect), |row_ui| {
                        row_ui.spacing_mut().item_spacing.x = 4.0;
                        row_ui.horizontal(|row_ui| {
                            let color = signal_color(signal.color).gamma_multiply(if visible {
                                1.0
                            } else {
                                0.35
                            });
                            let (dot_rect, _) = row_ui
                                .allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                            row_ui
                                .painter()
                                .circle_filled(dot_rect.center(), 5.0, color);
                            let can_id = format!(
                                "CAN {} · 0x{:X}",
                                signal.key.bus_id + 1,
                                signal.key.can_id
                            );
                            let eye_width = 20.0;
                            let can_id_width = 76.0;
                            let label_width = (row_ui.available_width()
                                - can_id_width
                                - eye_width
                                - 3.0 * row_ui.spacing().item_spacing.x)
                                .max(24.0);
                            row_ui.add_sized(
                                egui::vec2(label_width, 18.0),
                                egui::Label::new(
                                    egui::RichText::new(&signal.name)
                                        .font(sans_font(12.0, if selected { 600 } else { 500 }))
                                        .color(if !visible {
                                            TEXT_MUTED
                                        } else if selected {
                                            ACCENT
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                )
                                .truncate(),
                            );
                            row_ui.label(
                                egui::RichText::new(can_id)
                                    .font(mono_font(10.0, 400))
                                    .color(if visible { TEXT_SECONDARY } else { TEXT_MUTED }),
                            );
                            let eye = if visible { Lucide::Eye } else { Lucide::EyeOff };
                            let eye_response = row_ui
                                .add(
                                    egui::Button::image(
                                        components::icon_with_color(
                                            eye,
                                            12.0,
                                            if visible { TEXT_SECONDARY } else { TEXT_MUTED },
                                        )
                                        .image(),
                                    )
                                    .min_size(egui::vec2(20.0, 18.0))
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text(if visible {
                                    "隐藏曲线"
                                } else {
                                    "显示曲线"
                                });
                            if eye_response.clicked() {
                                state.apply(Command::ToggleSignalVisible(signal.key.clone()));
                            }
                        });
                    });

                    let detail_rect = egui::Rect::from_min_size(
                        egui::pos2(inner.left() + 12.0, inner.top() + 20.0),
                        egui::vec2(inner.width() - 12.0, 16.0),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(detail_rect), |row_ui| {
                        let summary = summaries
                            .and_then(|result| result.as_ref().ok())
                            .and_then(|summaries| summaries.get(index - row_start));
                        row_ui.horizontal(|row_ui| {
                            row_ui.spacing_mut().item_spacing.x = 4.0;
                            let value = summary
                                .and_then(|summary| summary.value)
                                .map_or_else(|| "--".to_owned(), |value| format!("{value:.3}"));
                            row_ui.label(
                                egui::RichText::new(value)
                                    .font(mono_font(11.0, 400))
                                    .color(if visible { TEXT_PRIMARY } else { TEXT_MUTED }),
                            );
                            if !signal.unit.is_empty() {
                                row_ui.label(
                                    egui::RichText::new(&signal.unit)
                                        .font(sans_font(10.0, 400))
                                        .color(TEXT_SECONDARY),
                                );
                            }
                            if cursor.is_some() {
                                row_ui.label(
                                    egui::RichText::new("游标值")
                                        .font(sans_font(10.0, 400))
                                        .color(TEXT_SECONDARY),
                                );
                            }
                            row_ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |right_ui| {
                                    if let Some(summary) = summary
                                        && let (Some(min), Some(max)) = (summary.min, summary.max)
                                    {
                                        right_ui.label(
                                            egui::RichText::new(format!("[{min} .. {max}]"))
                                                .font(mono_font(10.0, 400))
                                                .color(TEXT_SECONDARY),
                                        );
                                    }
                                },
                            );
                        });
                    });
                }
                if let Some(Err(error)) = summaries {
                    ui.colored_label(ERROR, format!("信号数据查询失败：{error}"));
                }
            });
            let splitter_width = 4.0;
            let handle_rect = egui::Rect::from_min_size(
                ui.max_rect().right_top() - egui::vec2(splitter_width, 0.0),
                egui::vec2(splitter_width, ui.max_rect().height()),
            );
            let handle = ui
                .allocate_rect(handle_rect, egui::Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if handle.dragged() {
                state.apply(Command::SetSidebarWidth(
                    state.ui.sidebar_width + handle.drag_delta().x,
                ));
            }
            ui.painter().rect_filled(
                handle_rect,
                0.0,
                if handle.hovered() || handle.dragged() {
                    ACCENT
                } else {
                    BORDER
                },
            );
        });

    if sidebar_state.add_signal_dialog {
        render_add_signal_dialog(
            root,
            state,
            sidebar_state,
            available_signal_groups,
            &mut events,
        );
    }
    events
}

#[derive(Clone, Copy)]
enum SignalChoiceRow {
    Channel(u8),
    Dbc(usize),
    Message(usize),
    Signal(usize, usize),
}

fn render_add_signal_dialog(
    root: &mut Ui,
    state: &mut AppState,
    dialog: &mut SidebarState,
    groups: &[DbcSignalGroup],
    events: &mut Vec<Event>,
) {
    let existing: BTreeSet<_> = state
        .chart
        .as_ref()
        .into_iter()
        .flat_map(|chart| chart.signals.iter().map(|signal| signal.key.clone()))
        .collect();
    let rows = visible_choice_rows(groups, &dialog.search);
    let selectable_keys: Vec<_> = rows
        .iter()
        .filter_map(|row| match row {
            SignalChoiceRow::Signal(group_index, signal_index) => {
                Some(groups[*group_index].signals[*signal_index].key.clone())
            }
            _ => None,
        })
        .collect();
    let mut is_open = dialog.add_signal_dialog;
    let mut close_dialog = false;
    egui::Window::new("添加曲线信号")
        .open(&mut is_open)
        .resizable(true)
        .default_size([520.0, 480.0])
        .show(root.ctx(), |ui| {
            ui.label("仅显示已启用并绑定到逻辑通道的 DBC 信号。");
            ui.label("新加入信号从加入时起采集，不会自动回填历史数据。");
            ui.label("可用 Ctrl/Cmd 多选或 Shift 连选。");
            ui.add(
                egui::TextEdit::singleline(&mut dialog.search)
                    .hint_text("搜索通道、报文 ID 或信号名称"),
            );
            egui::ScrollArea::vertical().show_rows(ui, 24.0, rows.len(), |ui, visible_rows| {
                for row_index in visible_rows {
                    match rows[row_index] {
                        SignalChoiceRow::Channel(bus_id) => {
                            ui.strong(format!("CAN {}", bus_id + 1));
                        }
                        SignalChoiceRow::Dbc(group_index) => {
                            ui.label(format!("  DBC · {}", groups[group_index].dbc_name));
                        }
                        SignalChoiceRow::Message(group_index) => {
                            let group = &groups[group_index];
                            ui.label(format!(
                                "    {} · {}0x{:X}{}",
                                group.message_name,
                                if group.is_extended { "EXT " } else { "" },
                                group.can_id,
                                if group.sender.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · {}", group.sender)
                                }
                            ));
                        }
                        SignalChoiceRow::Signal(group_index, signal_index) => {
                            let signal = &groups[group_index].signals[signal_index];
                            let mut checked = existing.contains(&signal.key)
                                || dialog.selected.contains(&signal.key);
                            let label = format!(
                                "      {}{}",
                                signal.name,
                                if signal.unit.is_empty() {
                                    String::new()
                                } else {
                                    format!(" ({})", signal.unit)
                                }
                            );
                            let response = ui.add_enabled(
                                !existing.contains(&signal.key),
                                egui::Checkbox::new(&mut checked, label),
                            );
                            if response.changed() {
                                let shift = ui.input(|input| input.modifiers.shift);
                                if shift && checked {
                                    let current = selectable_keys
                                        .iter()
                                        .position(|key| key == &signal.key)
                                        .unwrap_or(0);
                                    let anchor = dialog
                                        .range_anchor
                                        .as_ref()
                                        .and_then(|anchor| {
                                            selectable_keys.iter().position(|key| key == anchor)
                                        })
                                        .unwrap_or(current);
                                    for key in
                                        &selectable_keys[anchor.min(current)..=anchor.max(current)]
                                    {
                                        if !existing.contains(key) {
                                            dialog.selected.insert(key.clone());
                                        }
                                    }
                                } else if checked {
                                    dialog.selected.insert(signal.key.clone());
                                } else {
                                    dialog.selected.remove(&signal.key);
                                }
                                if !shift {
                                    dialog.range_anchor = Some(signal.key.clone());
                                }
                            }
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(format!("已选 {} 项", dialog.selected.len()));
                if ui
                    .add_enabled(!dialog.selected.is_empty(), egui::Button::new("应用"))
                    .clicked()
                {
                    events.extend(add_staged_signals(
                        state,
                        &groups
                            .iter()
                            .flat_map(|group| group.signals.iter().cloned())
                            .collect::<Vec<_>>(),
                        &dialog.selected,
                    ));
                    dialog.selected.clear();
                    dialog.range_anchor = None;
                }
                if ui.button("确定").clicked() {
                    if !dialog.selected.is_empty() {
                        events.extend(add_staged_signals(
                            state,
                            &groups
                                .iter()
                                .flat_map(|group| group.signals.iter().cloned())
                                .collect::<Vec<_>>(),
                            &dialog.selected,
                        ));
                    }
                    close_dialog = true;
                    dialog.selected.clear();
                    dialog.range_anchor = None;
                }
                if ui.button("取消").clicked() {
                    close_dialog = true;
                    dialog.selected.clear();
                    dialog.range_anchor = None;
                }
            });
        });
    dialog.add_signal_dialog = is_open && !close_dialog;
}

fn add_staged_signals(
    state: &mut AppState,
    available_signals: &[ChartSignalRef],
    selected: &BTreeSet<canscope_chartdata::SeriesKey>,
) -> Vec<Event> {
    let existing: BTreeSet<_> = state
        .chart
        .as_ref()
        .into_iter()
        .flat_map(|chart| chart.signals.iter().map(|signal| signal.key.clone()))
        .collect();
    let mut next = state
        .chart
        .as_ref()
        .map_or_else(Vec::new, |chart| chart.signals.clone());
    next.extend(
        available_signals
            .iter()
            .filter(|signal| selected.contains(&signal.key) && !existing.contains(&signal.key))
            .cloned(),
    );
    if next.len() == state.chart.as_ref().map_or(0, |chart| chart.signals.len()) {
        return Vec::new();
    }

    let mut events = Vec::new();
    if state.chart.is_none() {
        events.push(state.apply(Command::OpenPanel(PanelKind::Chart)));
    }
    events.push(state.apply(Command::SetChartSignals(next)));
    events
}

fn visible_choice_rows(groups: &[DbcSignalGroup], search: &str) -> Vec<SignalChoiceRow> {
    let query = search.trim().to_lowercase();
    let mut sorted: Vec<_> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| {
            query.is_empty()
                || group.dbc_name.to_lowercase().contains(&query)
                || group.message_name.to_lowercase().contains(&query)
                || group.sender.to_lowercase().contains(&query)
                || group.signals.iter().any(|signal| {
                    signal.name.to_lowercase().contains(&query)
                        || signal.unit.to_lowercase().contains(&query)
                        || format!("0x{:X}", group.can_id)
                            .to_lowercase()
                            .contains(&query)
                        || format!("can {}", group.bus_id + 1).contains(&query)
                })
        })
        .collect();
    sorted.sort_by(|(_, left), (_, right)| {
        (left.bus_id, &left.dbc_name, left.can_id, left.is_extended).cmp(&(
            right.bus_id,
            &right.dbc_name,
            right.can_id,
            right.is_extended,
        ))
    });

    let mut rows = Vec::new();
    let mut previous_channel = None;
    let mut previous_dbc: Option<(u8, String)> = None;
    for (group_index, group) in sorted {
        let channel = group.bus_id;
        if previous_channel != Some(channel) {
            rows.push(SignalChoiceRow::Channel(channel));
            previous_channel = Some(channel);
        }
        let dbc = (channel, group.dbc_name.clone());
        if previous_dbc.as_ref() != Some(&dbc) {
            rows.push(SignalChoiceRow::Dbc(group_index));
            previous_dbc = Some(dbc);
        }
        rows.push(SignalChoiceRow::Message(group_index));
        for (signal_index, signal) in group.signals.iter().enumerate() {
            if query.is_empty()
                || signal.name.to_lowercase().contains(&query)
                || signal.unit.to_lowercase().contains(&query)
                || format!("0x{:X}", group.can_id)
                    .to_lowercase()
                    .contains(&query)
                || format!("can {}", group.bus_id + 1).contains(&query)
                || group.message_name.to_lowercase().contains(&query)
                || group.dbc_name.to_lowercase().contains(&query)
                || group.sender.to_lowercase().contains(&query)
            {
                rows.push(SignalChoiceRow::Signal(group_index, signal_index));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_chartdata::SeriesKey;

    fn signal(name: &str, bus_id: u8, can_id: u32) -> ChartSignalRef {
        ChartSignalRef {
            key: SeriesKey {
                bus_id,
                can_id,
                is_extended: false,
                signal_name: name.into(),
            },
            name: name.into(),
            unit: String::new(),
            color: [72, 160, 220, 255],
        }
    }

    #[test]
    fn adding_staged_signals_opens_chart_and_avoids_duplicates() {
        let available = [signal("Speed", 0, 0x100), signal("Gear", 1, 0x200)];
        let selected = BTreeSet::from([available[0].key.clone(), available[1].key.clone()]);
        let mut state = AppState::default();

        let events = add_staged_signals(&mut state, &available, &selected);

        assert!(state.chart.is_some());
        assert_eq!(state.chart.as_ref().unwrap().signals, available.to_vec());
        assert_eq!(events.len(), 2);

        assert!(add_staged_signals(&mut state, &available, &selected).is_empty());
        assert_eq!(state.chart.as_ref().unwrap().signals.len(), 2);
    }

    #[test]
    fn signal_search_rows_keep_channel_and_message_hierarchy() {
        let groups = [DbcSignalGroup {
            bus_id: 0,
            dbc_name: "engine.dbc".into(),
            message_name: "Engine".into(),
            sender: "ECU".into(),
            can_id: 0x100,
            is_extended: false,
            signals: vec![signal("Speed", 0, 0x100)],
        }];
        let rows = visible_choice_rows(&groups, "speed");

        assert!(matches!(rows[0], SignalChoiceRow::Channel(0)));
        assert!(matches!(rows[1], SignalChoiceRow::Dbc(0)));
        assert!(matches!(rows[2], SignalChoiceRow::Message(0)));
        assert!(matches!(rows[3], SignalChoiceRow::Signal(0, 0)));
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn signal_summary_cache_refreshes_at_ten_hz_and_on_view_changes() {
        let key = signal("Speed", 0, 0x100).key;
        let cache = SignalSummaryCache {
            keys: vec![key.clone()],
            cursor_active: false,
            refreshed_at: 1.0,
            result: Ok(Vec::new()),
        };

        assert!(!cache.needs_refresh(&[key.clone()], false, 1.05));
        assert!(cache.needs_refresh(&[key.clone()], false, 1.11));
        assert!(cache.needs_refresh(&[], false, 1.05));
        assert!(cache.needs_refresh(&[key], true, 1.05));
    }
}
