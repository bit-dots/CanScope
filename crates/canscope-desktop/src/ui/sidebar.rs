use std::collections::BTreeSet;

use canscope_app_core::{AppState, ChartSignalRef, Command, DbcSignalGroup, Event, PanelKind};
use egui::Ui;

#[derive(Default)]
pub struct SidebarState {
    add_signal_dialog: bool,
    search: String,
    selected: BTreeSet<canscope_chartdata::SeriesKey>,
}

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    sidebar_state: &mut SidebarState,
    signals: &[ChartSignalRef],
    available_signal_groups: &[DbcSignalGroup],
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
            egui::ScrollArea::vertical().show_rows(ui, 24.0, signals.len(), |ui, rows| {
                for index in rows {
                    let signal = &signals[index];
                    let visible = state
                        .chart
                        .as_ref()
                        .is_some_and(|chart| chart.visible.contains(&signal.key));
                    let mut checked = visible;
                    if ui.checkbox(&mut checked, &signal.name).changed() {
                        state.apply(Command::ToggleSignalVisible(signal.key.clone()));
                    }
                }
            });
            if ui.button("添加信号…").clicked() {
                sidebar_state.add_signal_dialog = true;
                sidebar_state.search.clear();
                sidebar_state.selected.clear();
            }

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
    let mut is_open = dialog.add_signal_dialog;
    let mut close_dialog = false;
    egui::Window::new("添加曲线信号")
        .open(&mut is_open)
        .resizable(true)
        .default_size([520.0, 480.0])
        .show(root.ctx(), |ui| {
            ui.label("仅显示已启用并绑定到逻辑通道的 DBC 信号。");
            ui.label("新加入信号从加入时起采集，不会自动回填历史数据。");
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
                                if checked {
                                    dialog.selected.insert(signal.key.clone());
                                } else {
                                    dialog.selected.remove(&signal.key);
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
                    .add_enabled(!dialog.selected.is_empty(), egui::Button::new("添加"))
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
                    close_dialog = true;
                    dialog.selected.clear();
                }
                if ui.button("取消").clicked() {
                    close_dialog = true;
                    dialog.selected.clear();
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
}
