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
) -> Vec<Event> {
    let mut events = Vec::new();
    sync_channel_draft(panel_state, bindings, conflict);
    render_edit_status(ui, state, error);

    let can_edit = state.session.playback.state == PlaybackStatus::Stopped;
    let mut search = panel_state.database_search.clone();
    ui.horizontal(|ui| {
        ui.label("搜索");
        ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("DBC、CAN、ID、信号名或单位")
                .desired_width(240.0),
        );
    });
    ui.horizontal(|ui| {
        ui.heading("工程 DBC 资源");
        if ui
            .add_enabled(can_edit, egui::Button::new("导入 DBC…"))
            .clicked()
        {
            events.push(state.apply(Command::Dbc(DbcCommand::OpenFileDialog)));
        }
        if ui
            .add_enabled(
                can_edit && !panel_state.selected_resources.is_empty(),
                egui::Button::new("移除所选"),
            )
            .clicked()
        {
            panel_state.confirm_remove =
                Some(panel_state.selected_resources.iter().cloned().collect());
        }
        if ui
            .add_enabled(can_edit && !resources.is_empty(), egui::Button::new("清空"))
            .clicked()
        {
            panel_state.confirm_remove = Some(
                resources
                    .iter()
                    .map(|resource| resource.path.clone())
                    .collect(),
            );
        }
    });
    ui.label(format!("工程：{}", state.session.project.config.name));
    ui.small("移除 DBC 会立即生效并解除绑定；取消通道草稿不会恢复已移除的资源。");
    let filtered_resources: Vec<_> = resources
        .iter()
        .filter(|resource| {
            resource_matches_search(resource, &search, &panel_state.channels, signal_groups)
        })
        .collect();
    if filtered_resources.is_empty() {
        if resources.is_empty() {
            ui.label("尚未导入 DBC。导入后可在通道页绑定到逻辑通道。");
        } else {
            ui.label("没有匹配的 DBC 资源。");
        }
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        for resource in filtered_resources {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let mut selected = panel_state.selected_resources.contains(&resource.path);
                    if ui
                        .add_enabled(can_edit, egui::Checkbox::new(&mut selected, ""))
                        .changed()
                    {
                        if selected {
                            panel_state.selected_resources.insert(resource.path.clone());
                        } else {
                            panel_state.selected_resources.remove(&resource.path);
                        }
                    }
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
                if ui
                    .add_enabled(can_edit, egui::Button::new("移除"))
                    .clicked()
                {
                    panel_state.confirm_remove = Some(vec![resource.path.clone()]);
                }
            });
        }
    });
    if let Some(paths) = panel_state.confirm_remove.clone() {
        ui.horizontal(|ui| {
            ui.label(format!("移除 {} 个 DBC 资源并解除其绑定？", paths.len()));
            if ui
                .add_enabled(can_edit, egui::Button::new("确认移除"))
                .clicked()
            {
                remove_resources(state, &mut panel_state.channels, &paths, &mut events);
                panel_state.dirty = true;
                panel_state.selected_resources.clear();
                panel_state.confirm_remove = None;
            }
            if ui.button("取消").clicked() {
                panel_state.confirm_remove = None;
            }
        });
    }
    panel_state.database_search = search;
    events
}

fn remove_resources(
    state: &mut AppState,
    channels: &mut [ChannelBinding],
    paths: &[PathBuf],
    events: &mut Vec<Event>,
) {
    for path in paths {
        for channel in channels.iter_mut() {
            channel.dbc_paths.retain(|bound_path| bound_path != path);
        }
        events.push(state.apply(Command::Dbc(DbcCommand::Remove(path.clone()))));
    }
}
