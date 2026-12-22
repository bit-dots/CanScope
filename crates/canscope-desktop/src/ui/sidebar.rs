use std::collections::{BTreeMap, BTreeSet};

use crate::data::client::{ChartDataClient, SignalSummary};
#[cfg(test)]
use crate::theme::TEXT_PRIMARY;
use crate::theme::{mono_font, sans_font, signal_color};
use crate::ui::components;
use canscope_app_core::{AppState, ChartSignalRef, Command, DbcSignalGroup, Event, PanelKind};
use egui::Ui;
use egui_lucide::Lucide;

const SIGNAL_SUMMARY_REFRESH_SECONDS: f64 = 0.1;
const ADD_SIGNAL_DIALOG_WINDOW_ID: &str = "add-signal-dialog-v2";

#[derive(Default)]
pub struct SidebarState {
    add_signal_dialog: bool,
    search: String,
    selected: BTreeSet<canscope_chartdata::SeriesKey>,
    range_anchor: Option<canscope_chartdata::SeriesKey>,
    expanded_channels: BTreeSet<u8>,
    selected_dbc: Option<(u8, String)>,
    dbc_expanded: bool,
    expanded_sections: BTreeSet<SignalTreeSection>,
    expanded_messages: BTreeSet<(SignalTreeSection, u32, bool)>,
    expanded_nodes: BTreeSet<String>,
    summary_cache: Option<SignalSummaryCache>,
    signal_picker_left_width: Option<f32>,
}

impl SidebarState {
    pub(crate) fn open_add_signal_dialog(&mut self) {
        self.add_signal_dialog = true;
        self.search.clear();
        self.selected.clear();
        self.range_anchor = None;
        self.expanded_channels.clear();
        self.selected_dbc = None;
        self.dbc_expanded = true;
        self.expanded_sections.clear();
        self.expanded_messages.clear();
        self.expanded_nodes.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SignalTreeSection {
    Messages,
    NetworkNodes,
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
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    if !state.ui.sidebar_visible {
        if sidebar_state.add_signal_dialog {
            let _ = render_add_signal_dialog(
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
        .fill(palette.bg_secondary)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("信号")
                        .font(sans_font(11.0, 600))
                        .color(palette.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(palette.bg_tertiary)
                        .corner_radius(egui::CornerRadius::same(3))
                        .inner_margin(egui::Margin::symmetric(5, 0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(signals.len().to_string())
                                    .font(mono_font(10.0, 400))
                                    .color(palette.text_secondary),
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
                        palette.bg_secondary + palette.accent.linear_multiply(0.2)
                    } else if row_response.hovered() {
                        palette.bg_tertiary
                    } else {
                        palette.bg_secondary
                    };
                    ui.painter().rect_filled(row_rect, 0.0, row_fill);
                    ui.painter().line_segment(
                        [row_rect.left_bottom(), row_rect.right_bottom()],
                        egui::Stroke::new(1.0, palette.border),
                    );
                    if selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                row_rect.left_top(),
                                egui::vec2(3.0, row_rect.height()),
                            ),
                            0.0,
                            palette.accent,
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
                                            palette.text_muted
                                        } else if selected {
                                            palette.accent
                                        } else {
                                            palette.text_primary
                                        }),
                                )
                                .truncate(),
                            );
                            row_ui.label(
                                egui::RichText::new(can_id)
                                    .font(mono_font(10.0, 400))
                                    .color(if visible {
                                        palette.text_secondary
                                    } else {
                                        palette.text_muted
                                    }),
                            );
                            let eye = if visible { Lucide::Eye } else { Lucide::EyeOff };
                            let eye_response = row_ui
                                .add(
                                    egui::Button::image(
                                        components::icon_with_color(
                                            eye,
                                            12.0,
                                            if visible {
                                                palette.text_secondary
                                            } else {
                                                palette.text_muted
                                            },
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
                                egui::RichText::new(value).font(mono_font(11.0, 400)).color(
                                    if visible {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    },
                                ),
                            );
                            if !signal.unit.is_empty() {
                                row_ui.label(
                                    egui::RichText::new(&signal.unit)
                                        .font(sans_font(10.0, 400))
                                        .color(palette.text_secondary),
                                );
                            }
                            if cursor.is_some() {
                                row_ui.label(
                                    egui::RichText::new("游标值")
                                        .font(sans_font(10.0, 400))
                                        .color(palette.text_secondary),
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
                                                .color(palette.text_secondary),
                                        );
                                    }
                                },
                            );
                        });
                    });
                }
                if let Some(Err(error)) = summaries {
                    ui.colored_label(palette.error, format!("信号数据查询失败：{error}"));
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
                    palette.accent
                } else {
                    palette.border
                },
            );
        });

    if sidebar_state.add_signal_dialog {
        let _ = render_add_signal_dialog(
            root,
            state,
            sidebar_state,
            available_signal_groups,
            &mut events,
        );
    }
    events
}

fn render_add_signal_dialog(
    root: &mut Ui,
    state: &mut AppState,
    dialog: &mut SidebarState,
    groups: &[DbcSignalGroup],
    events: &mut Vec<Event>,
) -> Option<egui::Rect> {
    let palette = crate::theme::palette(root.ctx());
    let existing: BTreeSet<_> = state
        .chart
        .as_ref()
        .into_iter()
        .flat_map(|chart| chart.signals.iter().map(|signal| signal.key.clone()))
        .collect();
    let available_signals: Vec<_> = groups
        .iter()
        .flat_map(|group| group.signals.iter().cloned())
        .collect();
    let mut channels: BTreeMap<u8, BTreeSet<&str>> = BTreeMap::new();
    for group in groups {
        channels
            .entry(group.bus_id)
            .or_default()
            .insert(&group.dbc_name);
    }

    let selected_dbc = dialog.selected_dbc.clone();
    let query = dialog.search.trim().to_lowercase();
    let selected_groups: Vec<_> = selected_dbc
        .as_ref()
        .map(|(bus_id, dbc_name)| {
            groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.bus_id == *bus_id && group.dbc_name == *dbc_name)
                .filter(|(_, group)| signal_group_matches_query(group, &query))
                .map(|(index, _)| index)
                .collect()
        })
        .unwrap_or_default();
    let selectable_keys: Vec<_> = selected_groups
        .iter()
        .flat_map(|index| {
            let group = &groups[*index];
            visible_signal_indices(group, &query)
                .into_iter()
                .map(|signal_index| group.signals[signal_index].key.clone())
        })
        .collect();
    let mut is_open = dialog.add_signal_dialog;
    let mut close_dialog = false;
    let mut rendered_footer_rect = None;
    let window_id = root.scope_id().with(ADD_SIGNAL_DIALOG_WINDOW_ID);
    let available_size =
        (root.ctx().content_rect().size() - egui::Vec2::splat(16.0)).max(egui::Vec2::ZERO);
    let min_size = egui::vec2(560.0, 360.0).min(available_size);
    let default_size = egui::vec2(720.0, 520.0).min(available_size);
    let modal_response = egui::Modal::new(window_id.with("modal"))
        .backdrop_color(palette.overlay_bg)
        .show(root.ctx(), |_modal_ui| {
            let window_response = egui::Window::new("添加信号")
                .id(window_id)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .title_bar(false)
                .collapsible(false)
                .open(&mut is_open)
                .resizable(true)
                .default_size(default_size)
                .min_size(min_size)
                .max_size(available_size)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_secondary)
                        .stroke(egui::Stroke::new(1.0, palette.border))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(0)),
                )
                .show(root.ctx(), |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    let width = ui.available_width();
                    let height = ui.available_height();

                    let (header_rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        header_rect,
                        egui::CornerRadius {
                            nw: 5,
                            ne: 5,
                            sw: 0,
                            se: 0,
                        },
                        palette.bg_secondary,
                    );
                    ui.painter().text(
                        header_rect.left_center() + egui::vec2(12.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        "添加信号",
                        sans_font(12.0, 600),
                        palette.text_primary,
                    );
                    let close_rect = egui::Rect::from_center_size(
                        egui::pos2(header_rect.right() - 24.0, header_rect.center().y),
                        egui::vec2(24.0, 24.0),
                    );
                    let close =
                        ui.interact(close_rect, window_id.with("close"), egui::Sense::click());
                    if close.hovered() {
                        ui.painter().rect_filled(
                            close_rect,
                            egui::CornerRadius::same(4),
                            palette.bg_tertiary,
                        );
                    }
                    ui.put(
                        close_rect.shrink(5.0),
                        components::icon_with_color(Lucide::X, 14.0, palette.text_secondary),
                    );
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "关闭")
                    });
                    if close.clicked() {
                        close_dialog = true;
                    }

                    let footer_height = 52.0;
                    let body_height = (height - 36.0 - footer_height).max(0.0);
                    let splitter_width = 8.0;
                    let min_left_width = 160.0;
                    let max_left_width =
                        (width - 240.0 - splitter_width).clamp(min_left_width, 400.0);
                    let left_width = dialog
                        .signal_picker_left_width
                        .unwrap_or(200.0)
                        .clamp(min_left_width, max_left_width);
                    let (divider_rect, left_heading_rect, divider_active) = ui
                        .horizontal(|ui| {
                            let left_heading_rect = ui
                                .allocate_ui_with_layout(
                                    egui::vec2(left_width, body_height),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |left| {
                                        left.set_min_width(left_width);
                                        left.set_max_width(left_width);
                                        left.set_min_height(body_height);
                                        left.set_max_height(body_height);
                                        left.painter().rect_filled(
                                            left.max_rect(),
                                            0.0,
                                            palette.bg_secondary,
                                        );
                                        let (heading, _) = left.allocate_exact_size(
                                            egui::vec2(left_width, 32.0),
                                            egui::Sense::hover(),
                                        );
                                        left.painter().text(
                                            heading.left_center() + egui::vec2(10.0, 3.0),
                                            egui::Align2::LEFT_CENTER,
                                            "通道 / DBC",
                                            sans_font(11.0, 600),
                                            palette.text_secondary,
                                        );
                                        egui::ScrollArea::vertical()
                                            .id_salt("add-signal-dbc-list")
                                            .auto_shrink([false, false])
                                            .show(left, |list| {
                                                if channels.is_empty() {
                                                    list.add_space(20.0);
                                                    list.label(
                                                egui::RichText::new(
                                                    "暂无绑定的 DBC 文件\n请先在数据库管理器中导入",
                                                )
                                                .font(sans_font(11.0, 400))
                                                .color(palette.text_secondary),
                                            );
                                                }
                                                for (bus_id, dbcs) in &channels {
                                                    let expanded =
                                                        dialog.expanded_channels.contains(bus_id);
                                                    let response = signal_picker_tree_row(
                                                        list,
                                                        0,
                                                        Some(if expanded {
                                                            Lucide::ChevronDown
                                                        } else {
                                                            Lucide::ChevronRight
                                                        }),
                                                        Some(Lucide::Radio),
                                                        format!("CAN {}", bus_id + 1),
                                                        Some(format!("{} DBC", dbcs.len())),
                                                        false,
                                                        false,
                                                        false,
                                                        28.0,
                                                    );
                                                    if response.clicked() {
                                                        if !dialog.expanded_channels.insert(*bus_id)
                                                        {
                                                            dialog.expanded_channels.remove(bus_id);
                                                        }
                                                    }
                                                    if dialog.expanded_channels.contains(bus_id) {
                                                        for dbc_name in dbcs {
                                                            let selected =
                                                                dialog.selected_dbc.as_ref()
                                                                    == Some(&(
                                                                        *bus_id,
                                                                        (*dbc_name).to_owned(),
                                                                    ));
                                                            let dbc_response =
                                                                signal_picker_tree_row(
                                                                    list,
                                                                    1,
                                                                    None,
                                                                    Some(Lucide::File),
                                                                    (*dbc_name).to_owned(),
                                                                    None,
                                                                    selected,
                                                                    false,
                                                                    false,
                                                                    26.0,
                                                                );
                                                            if dbc_response.clicked() && !selected {
                                                                dialog.selected_dbc = Some((
                                                                    *bus_id,
                                                                    (*dbc_name).to_owned(),
                                                                ));
                                                                dialog.search.clear();
                                                                dialog.selected.clear();
                                                                dialog.range_anchor = None;
                                                                dialog.dbc_expanded = true;
                                                                dialog.expanded_sections.clear();
                                                                dialog.expanded_messages.clear();
                                                                dialog.expanded_nodes.clear();
                                                            }
                                                        }
                                                    }
                                                }
                                            });
                                        heading
                                    },
                                )
                                .inner;

                            let (divider_rect, divider_response) = ui.allocate_exact_size(
                                egui::vec2(splitter_width, body_height),
                                egui::Sense::drag(),
                            );
                            let divider_response = divider_response
                                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                                .on_hover_text("拖动以调整左栏宽度");
                            if divider_response.dragged() {
                                let current_width =
                                    dialog.signal_picker_left_width.unwrap_or(left_width);
                                dialog.signal_picker_left_width = Some(
                                    (current_width + divider_response.drag_delta().x)
                                        .clamp(min_left_width, max_left_width),
                                );
                            }
                            let divider_active =
                                divider_response.hovered() || divider_response.dragged();
                            let right_width = ui.available_width();
                            ui.allocate_ui_with_layout(
                                egui::vec2(right_width, body_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |right| {
                                    right.set_min_height(body_height);
                                    right.set_max_height(body_height);
                                    right.painter().rect_filled(
                                        right.max_rect(),
                                        0.0,
                                        palette.bg_secondary,
                                    );
                                    if let Some((_, dbc_name)) = dialog.selected_dbc.clone() {
                                        render_signal_search(right, &mut dialog.search);
                                        if selected_groups.is_empty() {
                                            render_signal_empty_state(right, "没有匹配的信号");
                                        } else {
                                            egui::ScrollArea::vertical()
                                                .id_salt("add-signal-signal-tree")
                                                .auto_shrink([false, false])
                                                .show(right, |tree| {
                                                    tree.add_space(4.0);
                                                    let root_row = signal_picker_tree_row(
                                                        tree,
                                                        0,
                                                        Some(
                                                            if dialog.dbc_expanded
                                                                || !query.is_empty()
                                                            {
                                                                Lucide::ChevronDown
                                                            } else {
                                                                Lucide::ChevronRight
                                                            },
                                                        ),
                                                        Some(Lucide::File),
                                                        dbc_name,
                                                        None,
                                                        false,
                                                        true,
                                                        false,
                                                        28.0,
                                                    );
                                                    if root_row.clicked() && query.is_empty() {
                                                        dialog.dbc_expanded = !dialog.dbc_expanded;
                                                    }
                                                    if dialog.dbc_expanded || !query.is_empty() {
                                                        render_signal_section(
                                                            tree,
                                                            groups,
                                                            &selected_groups,
                                                            &selectable_keys,
                                                            &existing,
                                                            dialog,
                                                            SignalTreeSection::Messages,
                                                            "Messages",
                                                            &query,
                                                        );
                                                        render_signal_network_nodes(
                                                            tree,
                                                            groups,
                                                            &selected_groups,
                                                            &selectable_keys,
                                                            &existing,
                                                            dialog,
                                                            &query,
                                                        );
                                                    }
                                                });
                                        }
                                    } else {
                                        render_signal_empty_state(
                                            right,
                                            "请在左侧选择一个 DBC 文件",
                                        );
                                    }
                                },
                            );
                            (divider_rect, left_heading_rect, divider_active)
                        })
                        .inner;

                    let body_top = header_rect.bottom();
                    let footer_rect = ui
                        .allocate_ui_with_layout(
                            egui::vec2(width, footer_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |footer| {
                                let footer_rect = footer.max_rect();
                                let content_rect = footer_rect.shrink2(egui::vec2(0.0, 5.0));
                                footer.scope_builder(
                                    egui::UiBuilder::new()
                                        .max_rect(content_rect)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                    |footer| {
                                        footer.add_space(12.0);
                                        footer.label(
                                            egui::RichText::new(format!(
                                                "已选中 {} 个信号",
                                                dialog.selected.len()
                                            ))
                                            .font(sans_font(11.0, 400))
                                            .color(palette.text_secondary),
                                        );
                                        footer.add_space(12.0);
                                        footer.label(
                                            egui::RichText::new(
                                                "Ctrl/Cmd 多选，Shift 连选（同一报文内）",
                                            )
                                            .font(sans_font(10.0, 400))
                                            .color(palette.text_muted),
                                        );
                                        footer.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |actions| {
                                                actions.add_space(10.0);
                                                if signal_picker_button(actions, "取消", false)
                                                    .clicked()
                                                {
                                                    close_dialog = true;
                                                }
                                                actions.add_space(6.0);
                                                if signal_picker_button(actions, "应用", false)
                                                    .clicked()
                                                    && !dialog.selected.is_empty()
                                                {
                                                    events.extend(add_staged_signals(
                                                        state,
                                                        &available_signals,
                                                        &dialog.selected,
                                                    ));
                                                    dialog.selected.clear();
                                                    dialog.range_anchor = None;
                                                }
                                                actions.add_space(6.0);
                                                if signal_picker_button(actions, "确定", true)
                                                    .clicked()
                                                {
                                                    if !dialog.selected.is_empty() {
                                                        events.extend(add_staged_signals(
                                                            state,
                                                            &available_signals,
                                                            &dialog.selected,
                                                        ));
                                                    }
                                                    close_dialog = true;
                                                }
                                            },
                                        );
                                    },
                                );
                                footer_rect
                            },
                        )
                        .inner;
                    rendered_footer_rect = Some(footer_rect);
                    let body_bottom = footer_rect.top();
                    ui.painter()
                        .rect_filled(divider_rect, 0.0, palette.bg_secondary);
                    ui.painter().line_segment(
                        [
                            egui::pos2(divider_rect.center().x, body_top),
                            egui::pos2(divider_rect.center().x, body_bottom),
                        ],
                        egui::Stroke::new(
                            if divider_active { 2.0 } else { 1.0 },
                            if divider_active {
                                palette.accent
                            } else {
                                palette.border
                            },
                        ),
                    );
                    ui.painter().line_segment(
                        [
                            egui::pos2(header_rect.left(), left_heading_rect.bottom()),
                            egui::pos2(divider_rect.center().x, left_heading_rect.bottom()),
                        ],
                        egui::Stroke::new(1.0, palette.border),
                    );
                    ui.painter().line_segment(
                        [header_rect.left_bottom(), header_rect.right_bottom()],
                        egui::Stroke::new(1.0, palette.border),
                    );
                    ui.painter().line_segment(
                        [
                            egui::pos2(header_rect.left(), body_bottom),
                            egui::pos2(header_rect.right(), body_bottom),
                        ],
                        egui::Stroke::new(1.0, palette.border),
                    );
                });
            window_response
        });
    dialog.add_signal_dialog = is_open && !close_dialog && !modal_response.should_close();
    if close_dialog || !dialog.add_signal_dialog {
        dialog.selected.clear();
        dialog.range_anchor = None;
    }
    rendered_footer_rect
}

fn signal_picker_button(ui: &mut Ui, label: &str, primary: bool) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let (
        inactive_fill,
        hovered_fill,
        active_fill,
        inactive_stroke,
        hovered_stroke,
        active_stroke,
        text,
    ) = if primary {
        (
            palette.accent,
            palette.accent_hover,
            palette.accent.gamma_multiply(0.88),
            egui::Stroke::new(1.0, palette.accent),
            egui::Stroke::new(1.0, palette.accent_hover),
            egui::Stroke::new(1.0, palette.accent),
            palette.accent_foreground,
        )
    } else {
        (
            palette.bg_secondary,
            palette.bg_tertiary,
            palette.bg_primary,
            egui::Stroke::new(1.0, palette.border),
            egui::Stroke::new(1.0, palette.border),
            egui::Stroke::new(1.0, palette.accent),
            palette.text_primary,
        )
    };
    ui.scope(|ui| {
        {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.bg_fill = inactive_fill;
            widgets.inactive.weak_bg_fill = inactive_fill;
            widgets.inactive.bg_stroke = inactive_stroke;
            widgets.hovered.bg_fill = hovered_fill;
            widgets.hovered.weak_bg_fill = hovered_fill;
            widgets.hovered.bg_stroke = hovered_stroke;
            widgets.active.bg_fill = active_fill;
            widgets.active.weak_bg_fill = active_fill;
            widgets.active.bg_stroke = active_stroke;
        }
        ui.add(
            egui::Button::new(
                egui::RichText::new(label)
                    .font(sans_font(11.0, 500))
                    .color(text),
            )
            .min_size(egui::vec2(0.0, 26.0))
            .corner_radius(egui::CornerRadius::same(4)),
        )
    })
    .inner
}

fn signal_group_matches_query(group: &DbcSignalGroup, query: &str) -> bool {
    query.is_empty()
        || group.dbc_name.to_lowercase().contains(query)
        || group.message_name.to_lowercase().contains(query)
        || group.sender.to_lowercase().contains(query)
        || format!("0x{:X}", group.can_id)
            .to_lowercase()
            .contains(query)
        || format!("can {}", group.bus_id + 1).contains(query)
        || group.signals.iter().any(|signal| {
            signal.name.to_lowercase().contains(query) || signal.unit.to_lowercase().contains(query)
        })
}

fn visible_signal_indices(group: &DbcSignalGroup, query: &str) -> Vec<usize> {
    let group_matches = query.is_empty()
        || group.message_name.to_lowercase().contains(query)
        || group.sender.to_lowercase().contains(query)
        || format!("0x{:X}", group.can_id)
            .to_lowercase()
            .contains(query)
        || format!("can {}", group.bus_id + 1).contains(query)
        || group.dbc_name.to_lowercase().contains(query);
    group
        .signals
        .iter()
        .enumerate()
        .filter(|(_, signal)| {
            group_matches
                || signal.name.to_lowercase().contains(query)
                || signal.unit.to_lowercase().contains(query)
        })
        .map(|(index, _)| index)
        .collect()
}

fn signal_picker_tree_row(
    ui: &mut Ui,
    depth: usize,
    arrow: Option<Lucide>,
    icon: Option<Lucide>,
    label: String,
    detail: Option<String>,
    selected: bool,
    accent_label: bool,
    disabled: bool,
    height: f32,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let text_color = if disabled {
        palette.text_muted
    } else if selected {
        palette.accent
    } else {
        palette.text_primary
    };
    if selected {
        ui.painter().rect_filled(
            rect,
            0.0,
            palette.bg_primary + palette.accent.linear_multiply(0.15),
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 0.0, palette.bg_tertiary.gamma_multiply(0.55));
    }

    let mut x = rect.left() + 8.0 + depth as f32 * 16.0;
    if let Some(arrow) = arrow {
        ui.put(
            egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 6.0), egui::vec2(12.0, 12.0)),
            components::icon_with_color(arrow, 12.0, palette.text_secondary),
        );
    }
    x += 16.0;
    if let Some(icon) = icon {
        ui.put(
            egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 6.0), egui::vec2(12.0, 12.0)),
            components::icon_with_color(
                icon,
                12.0,
                if accent_label {
                    palette.accent
                } else {
                    palette.text_secondary
                },
            ),
        );
    }
    x += 17.0;
    let font = sans_font(11.0, if selected || accent_label { 600 } else { 400 });
    let detail_width = detail
        .as_ref()
        .map(|detail| {
            ui.painter()
                .layout_no_wrap(detail.clone(), mono_font(10.0, 400), palette.text_secondary)
                .size()
                .x
                + 8.0
        })
        .unwrap_or_default();
    let text_width = (rect.right() - 8.0 - detail_width - x).max(0.0);
    let display_label =
        truncate_signal_picker_label(ui, &label, font.clone(), text_color, text_width);
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &display_label,
        font,
        text_color,
    );
    if let Some(detail) = detail {
        ui.painter().text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            detail,
            mono_font(10.0, 400),
            palette.text_secondary,
        );
    }
    let response = if display_label != label {
        response.on_hover_text(label.clone())
    } else {
        response
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !disabled, &label));
    response
}

fn truncate_signal_picker_label(
    ui: &Ui,
    label: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_width: f32,
) -> String {
    let painter = ui.painter();
    if painter
        .layout_no_wrap(label.to_owned(), font.clone(), color)
        .size()
        .x
        <= max_width
    {
        return label.to_owned();
    }

    let mut end = label.len();
    loop {
        let candidate = format!("{}…", &label[..end]);
        if painter
            .layout_no_wrap(candidate.clone(), font.clone(), color)
            .size()
            .x
            <= max_width
            || end == 0
        {
            return candidate;
        }
        end = label[..end]
            .char_indices()
            .last()
            .map_or(0, |(index, _)| index);
    }
}

fn signal_search_input(search: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(search)
        .id_salt("add-signal-search")
        .hint_text("搜索当前 DBC 中的信号")
        .font(sans_font(11.0, 400))
        .margin(egui::Margin::ZERO)
        .background_color(egui::Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .align(egui::Align2::LEFT_CENTER)
}

fn render_signal_search_contents(ui: &mut Ui, search: &mut String, rect: egui::Rect) -> egui::Rect {
    let palette = crate::theme::palette(ui.ctx());
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.horizontal_centered(|search_ui| {
        let icon = search_ui.add(components::icon_with_color(
            Lucide::Search,
            14.0,
            palette.text_secondary,
        ));
        let clear_width = if search.is_empty() { 0.0 } else { 20.0 };
        let input_width =
            (search_ui.available_width() - clear_width - search_ui.spacing().item_spacing.x)
                .max(0.0);
        search_ui.add_sized(egui::vec2(input_width, 28.0), signal_search_input(search));
        if !search.is_empty() {
            let clear_rect = egui::Rect::from_min_size(
                egui::pos2(
                    search_ui.available_rect_before_wrap().right() - 20.0,
                    rect.top() + 5.0,
                ),
                egui::vec2(20.0, 20.0),
            );
            let clear = search_ui.interact(
                clear_rect,
                search_ui.make_persistent_id("add-signal-search-clear"),
                egui::Sense::click(),
            );
            if clear.hovered() {
                search_ui.painter().rect_filled(
                    clear_rect,
                    egui::CornerRadius::same(3),
                    palette.bg_tertiary,
                );
            }
            search_ui.put(
                clear_rect.shrink(4.0),
                components::icon_with_color(Lucide::X, 12.0, palette.text_secondary),
            );
            clear.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "清空信号搜索")
            });
            if clear.clicked() {
                search.clear();
            }
        }
        icon.rect
    })
    .inner
}

fn render_signal_search(ui: &mut Ui, search: &mut String) {
    let palette = crate::theme::palette(ui.ctx());
    ui.add_space(10.0);
    let (row_rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
    let rect = row_rect.shrink2(egui::vec2(12.0, 0.0));
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(4), palette.bg_primary);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(4),
        egui::Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
    let content_rect = rect.shrink2(egui::vec2(9.0, 1.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |search_ui| {
        render_signal_search_contents(search_ui, search, rect);
    });
    ui.add_space(6.0);
}

fn render_signal_empty_state(ui: &mut Ui, message: &str) {
    let palette = crate::theme::palette(ui.ctx());
    let rect = ui.available_rect_before_wrap();
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        message,
        sans_font(12.0, 400),
        palette.text_secondary,
    );
    ui.advance_cursor_after_rect(rect);
}

fn render_signal_section(
    ui: &mut Ui,
    groups: &[DbcSignalGroup],
    group_indices: &[usize],
    selectable_keys: &[canscope_chartdata::SeriesKey],
    existing: &BTreeSet<canscope_chartdata::SeriesKey>,
    dialog: &mut SidebarState,
    section: SignalTreeSection,
    title: &str,
    query: &str,
) {
    let expanded = !query.is_empty() || dialog.expanded_sections.contains(&section);
    let response = signal_picker_tree_row(
        ui,
        1,
        Some(if expanded {
            Lucide::ChevronDown
        } else {
            Lucide::ChevronRight
        }),
        Some(Lucide::Layers),
        title.to_owned(),
        Some(group_indices.len().to_string()),
        false,
        false,
        false,
        30.0,
    );
    if response.clicked() && query.is_empty() {
        if !dialog.expanded_sections.insert(section) {
            dialog.expanded_sections.remove(&section);
        }
    }
    if !expanded {
        return;
    }
    for group_index in group_indices {
        render_signal_message(
            ui,
            &groups[*group_index],
            section,
            2,
            selectable_keys,
            existing,
            dialog,
            query,
        );
    }
}

fn render_signal_network_nodes(
    ui: &mut Ui,
    groups: &[DbcSignalGroup],
    group_indices: &[usize],
    selectable_keys: &[canscope_chartdata::SeriesKey],
    existing: &BTreeSet<canscope_chartdata::SeriesKey>,
    dialog: &mut SidebarState,
    query: &str,
) {
    let mut nodes: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for index in group_indices {
        let sender = &groups[*index].sender;
        if !sender.trim().is_empty() {
            nodes.entry(sender.clone()).or_default().push(*index);
        }
    }
    if nodes.is_empty() {
        return;
    }
    let section = SignalTreeSection::NetworkNodes;
    let expanded = !query.is_empty() || dialog.expanded_sections.contains(&section);
    let response = signal_picker_tree_row(
        ui,
        1,
        Some(if expanded {
            Lucide::ChevronDown
        } else {
            Lucide::ChevronRight
        }),
        Some(Lucide::Layers),
        "Network nodes".to_owned(),
        Some(nodes.len().to_string()),
        false,
        false,
        false,
        30.0,
    );
    if response.clicked() && query.is_empty() {
        if !dialog.expanded_sections.insert(section) {
            dialog.expanded_sections.remove(&section);
        }
    }
    if !expanded {
        return;
    }
    for (node, message_indices) in nodes {
        let expanded_node = !query.is_empty() || dialog.expanded_nodes.contains(&node);
        let signal_count: usize = message_indices
            .iter()
            .map(|index| visible_signal_indices(&groups[*index], query).len())
            .sum();
        let response = signal_picker_tree_row(
            ui,
            2,
            Some(if expanded_node {
                Lucide::ChevronDown
            } else {
                Lucide::ChevronRight
            }),
            Some(Lucide::Cpu),
            node.clone(),
            Some(format!(
                "{} msgs · {signal_count} sigs",
                message_indices.len()
            )),
            false,
            true,
            false,
            26.0,
        );
        if response.clicked() && query.is_empty() {
            if !dialog.expanded_nodes.insert(node.clone()) {
                dialog.expanded_nodes.remove(&node);
            }
        }
        if expanded_node {
            for group_index in message_indices {
                render_signal_message(
                    ui,
                    &groups[group_index],
                    section,
                    3,
                    selectable_keys,
                    existing,
                    dialog,
                    query,
                );
            }
        }
    }
}

fn render_signal_message(
    ui: &mut Ui,
    group: &DbcSignalGroup,
    section: SignalTreeSection,
    depth: usize,
    selectable_keys: &[canscope_chartdata::SeriesKey],
    existing: &BTreeSet<canscope_chartdata::SeriesKey>,
    dialog: &mut SidebarState,
    query: &str,
) {
    let palette = crate::theme::palette(ui.ctx());
    let key = (section, group.can_id, group.is_extended);
    let expanded = !query.is_empty() || dialog.expanded_messages.contains(&key);
    let detail = format!(
        "0x{:X} {} · {}",
        group.can_id,
        if group.is_extended { "EXT" } else { "STD" },
        group.sender
    );
    let response = signal_picker_tree_row(
        ui,
        depth,
        Some(if expanded {
            Lucide::ChevronDown
        } else {
            Lucide::ChevronRight
        }),
        Some(Lucide::Mail),
        group.message_name.clone(),
        Some(detail),
        false,
        false,
        false,
        26.0,
    );
    if response.clicked() && query.is_empty() {
        if !dialog.expanded_messages.insert(key) {
            dialog.expanded_messages.remove(&key);
        }
    }
    if !expanded {
        return;
    }
    for signal_index in visible_signal_indices(group, query) {
        let signal = &group.signals[signal_index];
        let is_existing = existing.contains(&signal.key);
        let selected = dialog.selected.contains(&signal.key);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
        if selected {
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(3),
                palette.bg_primary + palette.accent.linear_multiply(0.25),
            );
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rect.left_top(), egui::vec2(3.0, rect.height())),
                0.0,
                palette.accent,
            );
        } else if response.hovered() && !is_existing {
            ui.painter()
                .rect_filled(rect, 0.0, palette.accent.gamma_multiply(0.06));
        }

        let x = rect.left() + 8.0 + depth as f32 * 16.0 + 16.0;
        ui.put(
            egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 6.0), egui::vec2(12.0, 12.0)),
            components::icon_with_color(
                Lucide::Activity,
                12.0,
                if is_existing {
                    palette.text_muted
                } else {
                    palette.text_secondary
                },
            ),
        );
        let check_rect = egui::Rect::from_min_size(
            egui::pos2(x + 16.0, rect.center().y - 6.0),
            egui::vec2(12.0, 12.0),
        );
        ui.painter().rect(
            check_rect,
            egui::CornerRadius::same(2),
            if selected {
                palette.accent
            } else {
                palette.bg_primary
            },
            egui::Stroke::new(
                1.0,
                if is_existing || selected {
                    palette.accent
                } else {
                    palette.border
                },
            ),
            egui::StrokeKind::Inside,
        );
        if selected || is_existing {
            ui.put(
                check_rect.shrink(2.0),
                components::icon_with_color(
                    Lucide::Check,
                    8.0,
                    if selected {
                        palette.bg_primary
                    } else {
                        palette.success
                    },
                ),
            );
        }
        let label_color = if is_existing {
            palette.text_muted
        } else if selected {
            palette.accent
        } else {
            palette.text_primary
        };
        ui.painter().text(
            egui::pos2(x + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &signal.name,
            sans_font(11.0, if selected { 600 } else { 500 }),
            label_color,
        );
        if !signal.unit.is_empty() {
            ui.painter().text(
                egui::pos2(rect.right() - 10.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                &signal.unit,
                sans_font(10.0, 400),
                palette.text_secondary,
            );
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                !is_existing,
                selected || is_existing,
                &signal.name,
            )
        });
        if response.clicked() && !is_existing {
            let checked = !selected;
            let shift = ui.input(|input| input.modifiers.shift);
            if shift && checked {
                let current = selectable_keys
                    .iter()
                    .position(|key| key == &signal.key)
                    .unwrap_or(0);
                let anchor = dialog
                    .range_anchor
                    .as_ref()
                    .and_then(|anchor| selectable_keys.iter().position(|key| key == anchor))
                    .unwrap_or(current);
                for key in &selectable_keys[anchor.min(current)..=anchor.max(current)] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_chartdata::SeriesKey;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::{cell::RefCell, rc::Rc};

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
    fn signal_search_matches_message_metadata_and_filters_signal_rows() {
        let groups = [DbcSignalGroup {
            bus_id: 0,
            dbc_name: "engine.dbc".into(),
            message_name: "Engine".into(),
            sender: "ECU".into(),
            can_id: 0x100,
            is_extended: false,
            signals: vec![signal("Speed", 0, 0x100), signal("Load", 0, 0x100)],
        }];
        assert!(signal_group_matches_query(&groups[0], "engine"));
        assert_eq!(visible_signal_indices(&groups[0], "engine"), [0, 1]);
        assert_eq!(visible_signal_indices(&groups[0], "speed"), [0]);
    }

    #[test]
    fn signal_search_text_is_vertically_centered_in_its_input() {
        let mut search = "Speed".to_owned();
        let mut harness = Harness::builder()
            .with_size([320.0, 80.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                let output = signal_search_input(&mut search).desired_width(220.0).show(ui);
                let input_center_y = output.response.rect.center().y;
                let text_center_y = output.galley_pos.y + output.galley.size().y / 2.0;
                assert!(
                    (text_center_y - input_center_y).abs() <= 0.5,
                    "search text should be centered in the input: text_y={text_center_y}, input_y={input_center_y}"
                );
            });
        harness.run();
    }

    #[test]
    fn signal_search_icon_is_vertically_centered_in_its_input() {
        let mut search = String::new();
        let mut harness = Harness::builder()
            .with_size([320.0, 80.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(280.0, 28.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |row_ui| {
                        let row_rect = row_ui.max_rect();
                        let icon_rect =
                            render_signal_search_contents(row_ui, &mut search, row_rect);
                        assert!(
                            (icon_rect.center().y - row_rect.center().y).abs() <= 0.5,
                            "search icon should be centered in the input: icon_y={}, input_y={}",
                            icon_rect.center().y,
                            row_rect.center().y
                        );
                    },
                );
            });
        harness.run();
    }

    #[test]
    fn signal_picker_long_labels_truncate_with_unicode_intact() {
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let font = sans_font(11.0, 400);
            let label = truncate_signal_picker_label(
                ui,
                "XY-A国内车_Matrix_BodyCAN",
                font.clone(),
                TEXT_PRIMARY,
                80.0,
            );
            assert!(label.ends_with('…'));
            assert!(
                ui.painter()
                    .layout_no_wrap(label, font, TEXT_PRIMARY)
                    .size()
                    .x
                    <= 80.0
            );
        });
        harness.run();
    }

    fn signal_picker_button_fill(harness: &Harness<'_>, rect: egui::Rect) -> egui::Color32 {
        harness
            .output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.rect == rect => Some(shape.fill),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn signal_picker_buttons_show_hover_and_pressed_feedback() {
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            ui.horizontal(|ui| {
                signal_picker_button(ui, "取消", false);
                signal_picker_button(ui, "应用", false);
                signal_picker_button(ui, "确定", true);
            });
        });
        harness.run();

        for label in ["取消", "应用", "确定"] {
            let rect = harness.get_by_label(label).rect();
            let inactive_fill = signal_picker_button_fill(&harness, rect);

            harness.hover_at(rect.center());
            harness.run();
            let hovered_fill = signal_picker_button_fill(&harness, rect);
            assert_ne!(inactive_fill, hovered_fill, "{label} should react to hover");

            harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
            let active_fill = signal_picker_button_fill(&harness, rect);
            assert_ne!(
                hovered_fill, active_fill,
                "{label} should react when pressed"
            );

            harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
        }
    }

    #[test]
    fn add_signal_dialog_uses_channel_dbc_and_two_section_tree_layout() {
        let mut signals = vec![signal("Speed", 0, 0x100)];
        signals.extend((0..24).map(|index| signal(&format!("Signal {index}"), 0, 0x100)));
        let groups = vec![DbcSignalGroup {
            bus_id: 0,
            dbc_name: "engine.dbc".into(),
            message_name: "Engine".into(),
            sender: "ECU".into(),
            can_id: 0x100,
            is_extended: false,
            signals,
        }];
        let state = AppState::default();
        let mut dialog = SidebarState::default();
        dialog.add_signal_dialog = true;
        let events = Vec::new();
        let state = Rc::new(RefCell::new(state));
        let dialog = Rc::new(RefCell::new(dialog));
        let events = Rc::new(RefCell::new(events));
        let state_for_ui = Rc::clone(&state);
        let dialog_for_ui = Rc::clone(&dialog);
        let events_for_ui = Rc::clone(&events);
        let groups_for_ui = groups.clone();
        let dialog_rects = Rc::new(RefCell::new(Vec::new()));
        let dialog_rects_for_ui = Rc::clone(&dialog_rects);
        let footer_rects = Rc::new(RefCell::new(Vec::new()));
        let footer_rects_for_ui = Rc::clone(&footer_rects);
        let mut harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| {
                let window_id = ui.scope_id().with(ADD_SIGNAL_DIALOG_WINDOW_ID);
                if let Some(footer_rect) = render_add_signal_dialog(
                    ui,
                    &mut state_for_ui.borrow_mut(),
                    &mut dialog_for_ui.borrow_mut(),
                    &groups_for_ui,
                    &mut events_for_ui.borrow_mut(),
                ) {
                    footer_rects_for_ui.borrow_mut().push(footer_rect);
                }
                if let Some(rect) = ui.ctx().memory(|memory| memory.area_rect(window_id)) {
                    dialog_rects_for_ui.borrow_mut().push(rect);
                }
            });

        harness.run();
        let rects = dialog_rects.borrow();
        assert!(rects.len() >= 2);
        let footer_rects = footer_rects.borrow();
        let footer_rect = *footer_rects.last().unwrap();
        let footer_center_y = footer_rect.center().y;
        let selection_label_center_y = harness.get_by_label("已选中 0 个信号").rect().center().y;
        let selection_hint_center_y = harness
            .get_by_label("Ctrl/Cmd 多选，Shift 连选（同一报文内）")
            .rect()
            .center()
            .y;
        assert!(
            (selection_label_center_y - footer_center_y).abs() <= 1.0,
            "selection status should be centered in the footer: label_y={selection_label_center_y}, footer_y={footer_center_y}"
        );
        assert!(
            (selection_hint_center_y - footer_center_y).abs() <= 1.0,
            "selection hint should be centered in the footer: hint_y={selection_hint_center_y}, footer_y={footer_center_y}"
        );
        for label in ["确定", "应用", "取消"] {
            let button_center_y = harness.get_by_label(label).rect().center().y;
            assert!(
                (button_center_y - footer_center_y).abs() <= 1.0,
                "{label} button should be centered in the footer: button_y={button_center_y}, footer_y={footer_center_y}"
            );
        }
        let widths: Vec<_> = rects.iter().map(|rect| rect.width()).collect();
        assert!(
            widths.last().unwrap() <= &(widths[0] + 1.0),
            "signal chooser width should remain stable across frames: {widths:?}"
        );
        assert!(
            widths[0] <= 800.0,
            "signal chooser should not fill the parent width"
        );
        let screen_center = harness.ctx.content_rect().center();
        let window_center = rects.last().unwrap().center();
        assert!(
            window_center.distance(screen_center) <= 1.0,
            "signal chooser should open centered: window={window_center:?}, screen={screen_center:?}"
        );
        let dialog_top = rects.last().unwrap().top();
        let initial_height = rects.last().unwrap().height();
        drop(footer_rects);
        drop(rects);
        let divider_center = egui::pos2(
            footer_rect.left() + 204.0,
            (dialog_top + footer_rect.top()) / 2.0,
        );
        let dragged_divider = divider_center + egui::vec2(48.0, 0.0);
        harness.drag_at(divider_center);
        harness.run();
        harness.hover_at(dragged_divider);
        harness.run();
        harness.drop_at(dragged_divider);
        harness.run();
        assert_eq!(
            dialog.borrow().signal_picker_left_width,
            Some(248.0),
            "dragging the divider should update the left column width"
        );
        harness
            .get_by_role_and_label(egui::Role::Button, "CAN 1")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(egui::Role::Button, "engine.dbc")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(egui::Role::Button, "Messages")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(egui::Role::Button, "Engine")
            .click();
        harness.run();
        let expanded_height = dialog_rects.borrow().last().unwrap().height();
        assert!(
            (expanded_height - initial_height).abs() <= 1.0,
            "expanding the signal tree should not resize the dialog: initial={initial_height}, expanded={expanded_height}"
        );
        harness.get_by_role_and_label(egui::Role::CheckBox, "Speed");
        harness.get_by_role_and_label(egui::Role::Button, "Network nodes");
        harness
            .get_by_role_and_label(egui::Role::CheckBox, "Speed")
            .click();
        harness.run();
        harness.get_by_label("已选中 1 个信号");
        harness.get_by_label("应用").click();
        harness.run();
        drop(harness);
        assert_eq!(
            state.borrow().chart.as_ref().unwrap().signals,
            vec![signal("Speed", 0, 0x100)]
        );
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
