use std::path::PathBuf;

use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcConflictPolicy, DbcResource, Event,
};
use egui::Ui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ResourceTab {
    #[default]
    Dbcs,
    Channels,
}

#[derive(Default)]
pub struct ResourcePanelState {
    tab: ResourceTab,
    channels: Vec<ChannelBinding>,
    conflict: DbcConflictPolicy,
    dirty: bool,
    confirm_remove: Option<PathBuf>,
}

pub fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    signal_groups: &[canscope_app_core::DbcSignalGroup],
    error: Option<&str>,
) -> Vec<Event> {
    let mut events = Vec::new();
    if !panel_state.dirty {
        panel_state.channels = bindings.to_vec();
        panel_state.conflict = conflict;
    }

    ui.horizontal(|ui| {
        if ui
            .selectable_label(panel_state.tab == ResourceTab::Dbcs, "DBC 资源")
            .clicked()
        {
            panel_state.tab = ResourceTab::Dbcs;
        }
        if ui
            .selectable_label(panel_state.tab == ResourceTab::Channels, "通道 / 网络")
            .clicked()
        {
            panel_state.tab = ResourceTab::Channels;
        }
    });
    ui.separator();

    if let Some(error) = error {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
        ui.separator();
    }

    match panel_state.tab {
        ResourceTab::Dbcs => {
            ui.horizontal(|ui| {
                ui.heading("工程 DBC 资源");
                if ui.button("导入 DBC…").clicked() {
                    events.push(state.apply(Command::Dbc(DbcCommand::OpenFileDialog)));
                }
            });
            ui.label(format!("工程：{}", state.session.project.config.name));
            if resources.is_empty() {
                ui.label("尚未导入 DBC。导入后可在通道页绑定到逻辑通道。");
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for resource in resources {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&resource.name);
                            ui.label(resource.path.display().to_string());
                        });
                        let bound_channels: Vec<_> = panel_state
                            .channels
                            .iter()
                            .filter(|channel| channel.dbc_paths.contains(&resource.path))
                            .map(|channel| format!("CAN {}", channel.bus_id + 1))
                            .collect();
                        if !bound_channels.is_empty() {
                            ui.label(format!("已绑定：{}", bound_channels.join("、")));
                        }
                        if panel_state.confirm_remove.as_ref() == Some(&resource.path) {
                            ui.horizontal(|ui| {
                                ui.label("移除资源并解除所有绑定？");
                                if ui.button("确认移除").clicked() {
                                    for channel in &mut panel_state.channels {
                                        channel.dbc_paths.retain(|path| path != &resource.path);
                                    }
                                    panel_state.dirty = true;
                                    panel_state.confirm_remove = None;
                                    events.push(state.apply(Command::Dbc(DbcCommand::Remove(
                                        resource.path.clone(),
                                    ))));
                                }
                                if ui.button("取消").clicked() {
                                    panel_state.confirm_remove = None;
                                }
                            });
                        } else if ui.button("移除").clicked() {
                            panel_state.confirm_remove = Some(resource.path.clone());
                        }
                    });
                }
            });
        }
        ResourceTab::Channels => {
            ui.horizontal(|ui| {
                ui.heading("逻辑通道");
                if ui.button("新增通道").clicked() {
                    if let Some(bus_id) = (0..16).find(|bus_id| {
                        !panel_state
                            .channels
                            .iter()
                            .any(|channel| channel.bus_id == *bus_id)
                    }) {
                        panel_state.channels.push(ChannelBinding::new(bus_id));
                        panel_state.channels.sort_by_key(|channel| channel.bus_id);
                        panel_state.dirty = true;
                    }
                }
            });
            egui::ComboBox::from_label("DBC 冲突策略")
                .selected_text(conflict_label(panel_state.conflict))
                .show_ui(ui, |ui| {
                    for (policy, label) in [
                        (DbcConflictPolicy::LastWins, "后绑定优先"),
                        (DbcConflictPolicy::FirstWins, "先绑定优先"),
                    ] {
                        if ui
                            .selectable_value(&mut panel_state.conflict, policy, label)
                            .changed()
                        {
                            panel_state.dirty = true;
                        }
                    }
                });
            if panel_state.channels.is_empty() {
                ui.label("尚未创建逻辑通道。");
            }
            let mut remove_channel = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for channel in &mut panel_state.channels {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(format!("CAN {}", channel.bus_id + 1));
                            if ui.checkbox(&mut channel.enabled, "启用").changed() {
                                panel_state.dirty = true;
                            }
                            if channel.dbc_paths.is_empty() && ui.small_button("删除通道").clicked()
                            {
                                remove_channel = Some(channel.bus_id);
                            }
                        });
                        for resource in resources {
                            let mut selected = channel.dbc_paths.contains(&resource.path);
                            if ui.checkbox(&mut selected, &resource.name).changed() {
                                if selected {
                                    channel.dbc_paths.push(resource.path.clone());
                                } else {
                                    channel.dbc_paths.retain(|path| path != &resource.path);
                                }
                                panel_state.dirty = true;
                            }
                        }
                        for index in 0..channel.dbc_paths.len() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    channel
                                        .dbc_paths
                                        .get(index)
                                        .and_then(|path| {
                                            resources.iter().find(|resource| &resource.path == path)
                                        })
                                        .map_or_else(
                                            || "未知 DBC".to_string(),
                                            |resource| resource.name.clone(),
                                        ),
                                );
                                if index > 0 && ui.small_button("↑").clicked() {
                                    channel.dbc_paths.swap(index, index - 1);
                                    panel_state.dirty = true;
                                }
                                if index + 1 < channel.dbc_paths.len()
                                    && ui.small_button("↓").clicked()
                                {
                                    channel.dbc_paths.swap(index, index + 1);
                                    panel_state.dirty = true;
                                }
                            });
                        }
                    });
                }
            });
            if let Some(bus_id) = remove_channel {
                panel_state.channels.retain(|item| item.bus_id != bus_id);
                panel_state.dirty = true;
            }
            ui.separator();
            ui.heading("已应用网络信号");
            for bus_id in 0..16 {
                let channel_groups: Vec<_> = signal_groups
                    .iter()
                    .filter(|group| group.bus_id == bus_id)
                    .collect();
                if channel_groups.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(format!("CAN {}", bus_id + 1)).show(ui, |ui| {
                    for group in &channel_groups {
                        egui::CollapsingHeader::new(format!("DBC · {}", group.dbc_name)).show(
                            ui,
                            |ui| {
                                egui::CollapsingHeader::new(format!(
                                    "{} · {}0x{:X}",
                                    group.message_name,
                                    if group.is_extended { "EXT " } else { "" },
                                    group.can_id
                                ))
                                .show(ui, |ui| {
                                    for signal in &group.signals {
                                        ui.label(format!("{} ({})", signal.name, signal.unit));
                                    }
                                });
                            },
                        );
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(panel_state.dirty, egui::Button::new("应用"))
                    .clicked()
                {
                    append_channel_changes(
                        state,
                        bindings,
                        &panel_state.channels,
                        conflict,
                        panel_state.conflict,
                        &mut events,
                    );
                    panel_state.dirty = false;
                }
                if ui
                    .add_enabled(panel_state.dirty, egui::Button::new("取消"))
                    .clicked()
                {
                    panel_state.channels = bindings.to_vec();
                    panel_state.conflict = conflict;
                    panel_state.dirty = false;
                }
            });
        }
    }
    events
}

fn append_channel_changes(
    state: &mut AppState,
    current: &[ChannelBinding],
    draft: &[ChannelBinding],
    current_conflict: DbcConflictPolicy,
    draft_conflict: DbcConflictPolicy,
    events: &mut Vec<Event>,
) {
    for channel in current {
        if !draft.iter().any(|item| item.bus_id == channel.bus_id) {
            if !channel.dbc_paths.is_empty() {
                events.push(state.apply(Command::Dbc(DbcCommand::SetChannelBindings {
                    bus_id: channel.bus_id,
                    enabled: channel.enabled,
                    paths: Vec::new(),
                })));
            }
            events.push(state.apply(Command::Dbc(DbcCommand::RemoveChannel(channel.bus_id))));
        }
    }
    for channel in draft {
        if current.iter().find(|item| item.bus_id == channel.bus_id) != Some(channel) {
            events.push(state.apply(Command::Dbc(DbcCommand::SetChannelBindings {
                bus_id: channel.bus_id,
                enabled: channel.enabled,
                paths: channel.dbc_paths.clone(),
            })));
        }
    }
    if current_conflict != draft_conflict {
        events.push(state.apply(Command::Dbc(DbcCommand::SetConflictPolicy(draft_conflict))));
    }
}

fn conflict_label(policy: DbcConflictPolicy) -> &'static str {
    match policy {
        DbcConflictPolicy::LastWins => "后绑定优先",
        DbcConflictPolicy::FirstWins => "先绑定优先",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applying_channel_draft_emits_bindings_and_conflict_policy() {
        let current = Vec::new();
        let mut draft = vec![ChannelBinding::new(0)];
        draft[0].dbc_paths.push(PathBuf::from("engine.dbc"));
        draft[0].enabled = false;
        let mut state = AppState::default();
        let mut events = Vec::new();

        append_channel_changes(
            &mut state,
            &current,
            &draft,
            DbcConflictPolicy::LastWins,
            DbcConflictPolicy::FirstWins,
            &mut events,
        );

        assert_eq!(
            events,
            vec![
                Event::DbcCommandRequested(DbcCommand::SetChannelBindings {
                    bus_id: 0,
                    enabled: false,
                    paths: vec![PathBuf::from("engine.dbc")],
                }),
                Event::DbcCommandRequested(DbcCommand::SetConflictPolicy(
                    DbcConflictPolicy::FirstWins
                )),
            ]
        );
    }

    #[test]
    fn removing_a_channel_from_draft_emits_remove_command() {
        let mut channel = ChannelBinding::new(3);
        channel.dbc_paths.push(PathBuf::from("engine.dbc"));
        let current = vec![channel];
        let mut state = AppState::default();
        let mut events = Vec::new();

        append_channel_changes(
            &mut state,
            &current,
            &[],
            DbcConflictPolicy::LastWins,
            DbcConflictPolicy::LastWins,
            &mut events,
        );

        assert_eq!(
            events,
            vec![
                Event::DbcCommandRequested(DbcCommand::SetChannelBindings {
                    bus_id: 3,
                    enabled: true,
                    paths: Vec::new(),
                }),
                Event::DbcCommandRequested(DbcCommand::RemoveChannel(3)),
            ]
        );
    }
}
