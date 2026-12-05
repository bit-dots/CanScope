use super::*;

pub(super) fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    signal_groups: &[canscope_app_core::DbcSignalGroup],
    error: Option<&str>,
    close_dialog: &mut bool,
) -> Vec<Event> {
    let mut events = Vec::new();
    sync_channel_draft(panel_state, bindings, conflict);
    render_edit_status(ui, state, error);

    let mut search = panel_state.channel_search.clone();
    ui.horizontal(|ui| {
        ui.label("搜索");
        ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("DBC、CAN、ID、信号名或单位")
                .desired_width(240.0),
        );
    });

    let can_edit = state.session.playback.state == PlaybackStatus::Stopped;
    let mut selected_channel = panel_state.selected_channel;
    let mut remove_channel = None;
    ui.horizontal(|ui| {
        ui.heading("逻辑通道");
        if ui
            .add_enabled(can_edit, egui::Button::new("新增通道"))
            .clicked()
        {
            if let Some(bus_id) = (0..16).find(|bus_id| {
                !panel_state
                    .channels
                    .iter()
                    .any(|channel| channel.bus_id == *bus_id)
            }) {
                panel_state.channels.push(ChannelBinding::new(bus_id));
                panel_state.channels.sort_by_key(|channel| channel.bus_id);
                selected_channel = Some(bus_id);
                panel_state.dirty = true;
            }
        }
    });
    ui.add_enabled_ui(can_edit, |ui| {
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
    });
    if panel_state.channels.is_empty() {
        ui.label("尚未创建逻辑通道。");
    }
    ui.columns(2, |columns| {
        columns[0].set_min_width(120.0);
        egui::ScrollArea::vertical().show(&mut columns[0], |ui| {
            for channel in &panel_state.channels {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(
                            selected_channel == Some(channel.bus_id),
                            format!("CAN {}", channel.bus_id + 1),
                        )
                        .clicked()
                    {
                        selected_channel = Some(channel.bus_id);
                    }
                    if channel.dbc_paths.is_empty()
                        && ui
                            .add_enabled(can_edit, egui::Button::new("删除"))
                            .on_hover_text("删除通道")
                            .clicked()
                    {
                        remove_channel = Some(channel.bus_id);
                    }
                });
            }
        });
        columns[1].vertical(|ui| {
            if let Some(bus_id) = selected_channel
                && let Some(channel) = panel_state
                    .channels
                    .iter_mut()
                    .find(|channel| channel.bus_id == bus_id)
            {
                ui.heading(format!("CAN {}", channel.bus_id + 1));
                if ui
                    .add_enabled(
                        can_edit,
                        egui::Checkbox::new(&mut channel.enabled, "启用 DBC 解析"),
                    )
                    .changed()
                {
                    panel_state.dirty = true;
                }
                ui.separator();
                ui.label("硬件映射（暂未支持）");
                ui.label(format!("数据库 · {} 项", channel.dbc_paths.len()));
                let mut remove_binding = None;
                for index in 0..channel.dbc_paths.len() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. ", index + 1));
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
                        if index > 0
                            && ui
                                .add_enabled(
                                    can_edit,
                                    egui::Button::image(Lucide::ArrowUp.size(16.0).image())
                                        .min_size(egui::vec2(28.0, 28.0)),
                                )
                                .on_hover_text("上移")
                                .clicked()
                        {
                            channel.dbc_paths.swap(index, index - 1);
                            panel_state.dirty = true;
                        }
                        if index + 1 < channel.dbc_paths.len()
                            && ui
                                .add_enabled(
                                    can_edit,
                                    egui::Button::image(Lucide::ArrowDown.size(16.0).image())
                                        .min_size(egui::vec2(28.0, 28.0)),
                                )
                                .on_hover_text("下移")
                                .clicked()
                        {
                            channel.dbc_paths.swap(index, index + 1);
                            panel_state.dirty = true;
                        }
                        if ui
                            .add_enabled(can_edit, egui::Button::new("解除"))
                            .clicked()
                        {
                            remove_binding = Some(index);
                        }
                    });
                }
                if let Some(index) = remove_binding {
                    channel.dbc_paths.remove(index);
                    panel_state.dirty = true;
                }
                ui.add_enabled_ui(can_edit, |ui| {
                    ui.menu_button("添加 DBC", |ui| {
                        let available: Vec<_> = resources
                            .iter()
                            .filter(|resource| {
                                !channel.dbc_paths.contains(&resource.path)
                                    && resource_matches_search(
                                        resource,
                                        &search,
                                        std::slice::from_ref(channel),
                                        signal_groups,
                                    )
                            })
                            .collect();
                        if available.is_empty() {
                            ui.label("暂无可绑定的 DBC");
                        }
                        for resource in available {
                            if ui.button(&resource.name).clicked() {
                                channel.dbc_paths.push(resource.path.clone());
                                panel_state.dirty = true;
                                ui.close();
                            }
                        }
                    });
                });
                if channel.dbc_paths.is_empty()
                    && ui
                        .add_enabled(can_edit, egui::Button::new("删除通道"))
                        .clicked()
                {
                    remove_channel = Some(channel.bus_id);
                }
                ui.separator();
                ui.heading("已应用网络信号");
                let channel_groups: Vec<_> = signal_groups
                    .iter()
                    .filter(|group| {
                        group.bus_id == channel.bus_id
                            && signal_group_matches_search(group, &search)
                    })
                    .collect();
                for group in channel_groups {
                    egui::CollapsingHeader::new(format!(
                        "{} · {}0x{:X}",
                        group.message_name,
                        if group.is_extended { "EXT " } else { "" },
                        group.can_id
                    ))
                    .show(ui, |ui| {
                        ui.label(format!("DBC · {}", group.dbc_name));
                        for signal in &group.signals {
                            let label = if signal.unit.is_empty() {
                                signal.name.clone()
                            } else {
                                format!("{} ({})", signal.name, signal.unit)
                            };
                            if ui.selectable_label(false, label).clicked() {
                                events.push(select_can_id_filter(state, group.can_id));
                            }
                        }
                    });
                }
            }
        });
    });
    if let Some(bus_id) = remove_channel {
        panel_state.channels.retain(|item| item.bus_id != bus_id);
        selected_channel = panel_state.channels.first().map(|channel| channel.bus_id);
        panel_state.dirty = true;
    }
    panel_state.selected_channel = selected_channel;
    ui.separator();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(can_edit && panel_state.dirty, egui::Button::new("应用"))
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
            *close_dialog = true;
        }
        if ui
            .add_enabled(can_edit && panel_state.dirty, egui::Button::new("取消"))
            .clicked()
        {
            panel_state.discard_draft(bindings, conflict);
            *close_dialog = true;
        }
    });
    panel_state.channel_search = search;
    events
}
