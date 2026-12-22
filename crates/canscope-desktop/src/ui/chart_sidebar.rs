use crate::data::client::{ChartDataClient, SignalSummary};
use crate::theme::{mono_font, sans_font, signal_color};
use crate::ui::{components, signal_picker};
use canscope_app_core::{AppState, ChartSignalRef, Command, DbcSignalGroup, Event, PanelKind};
use egui::Ui;
use egui_lucide::Lucide;

const SIGNAL_SUMMARY_REFRESH_SECONDS: f64 = 0.1;

#[derive(Default)]
pub struct SidebarState {
    signal_picker: signal_picker::SignalPickerState,
    summary_cache: Option<SignalSummaryCache>,
}

impl SidebarState {
    pub(crate) fn open_add_signal_dialog(&mut self) {
        self.signal_picker.open();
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
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    if !state.ui.sidebar_visible {
        if sidebar_state.signal_picker.is_open() {
            let _ = signal_picker::render_dialog(
                root,
                state,
                &mut sidebar_state.signal_picker,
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

    if sidebar_state.signal_picker.is_open() {
        let _ = signal_picker::render_dialog(
            root,
            state,
            &mut sidebar_state.signal_picker,
            available_signal_groups,
            &mut events,
        );
    }
    events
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
