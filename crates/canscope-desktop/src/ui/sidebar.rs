use canscope_app_core::{AppState, ChartSignalRef, Command, Event, PanelKind};
use egui::Ui;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    signals: &[ChartSignalRef],
    available_signals: &[ChartSignalRef],
) -> Vec<Event> {
    let mut events = Vec::new();
    if !state.ui.sidebar_visible {
        return events;
    }

    egui::Panel::left("sidebar")
        .exact_size(state.ui.sidebar_width)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("信号");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(signals.len().to_string());
                    if ui.small_button("收起").clicked() {
                        state.apply(Command::ToggleSidebar);
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for signal in signals {
                    let visible = state
                        .chart
                        .as_ref()
                        .is_some_and(|chart| chart.visible.contains(&signal.key));
                    let mut checked = visible;
                    if ui.checkbox(&mut checked, &signal.name).changed() {
                        state.apply(Command::ToggleSignalVisible(signal.key.clone()));
                    }
                }
                ui.separator();
                egui::CollapsingHeader::new("添加到曲线")
                    .default_open(false)
                    .show(ui, |ui| {
                        for bus_id in 0..16 {
                            let channel_signals: Vec<_> = available_signals
                                .iter()
                                .filter(|signal| signal.key.bus_id == bus_id)
                                .collect();
                            if channel_signals.is_empty() {
                                continue;
                            }
                            egui::CollapsingHeader::new(format!("CAN {}", bus_id + 1))
                                .default_open(false)
                                .show(ui, |ui| {
                                    for signal in &channel_signals {
                                        let is_selected =
                                            state.chart.as_ref().is_some_and(|chart| {
                                                chart
                                                    .signals
                                                    .iter()
                                                    .any(|item| item.key == signal.key)
                                            });
                                        let mut selected = is_selected;
                                        let label =
                                            format!("{} · 0x{:X}", signal.name, signal.key.can_id);
                                        if ui.checkbox(&mut selected, label).changed() {
                                            let mut next = state
                                                .chart
                                                .as_ref()
                                                .map_or_else(Vec::new, |chart| {
                                                    chart.signals.clone()
                                                });
                                            if selected {
                                                next.push((*signal).clone());
                                            } else {
                                                next.retain(|item| item.key != signal.key);
                                            }
                                            if state.chart.is_none() {
                                                state.apply(Command::OpenPanel(PanelKind::Chart));
                                            }
                                            events
                                                .push(state.apply(Command::SetChartSignals(next)));
                                        }
                                    }
                                });
                        }
                    });
            });

            let handle_rect = egui::Rect::from_min_size(
                ui.max_rect().right_top() - egui::vec2(5.0, 0.0),
                egui::vec2(10.0, ui.max_rect().height()),
            );
            let handle = ui.allocate_rect(handle_rect, egui::Sense::drag());
            if handle.dragged() {
                state.apply(Command::SetSidebarWidth(
                    state.ui.sidebar_width + handle.drag_delta().x,
                ));
            }
        });
    events
}
