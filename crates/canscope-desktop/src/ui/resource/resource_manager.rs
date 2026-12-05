use super::*;

pub(super) fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    signal_groups: &[canscope_app_core::DbcSignalGroup],
) -> Vec<Event> {
    let mut events = Vec::new();
    ui.horizontal(|ui| {
        ui.strong(&state.session.project.config.name);
        ui.separator();
        if ui
            .selectable_label(panel_state.explorer_tab == ExplorerTab::Project, "项目资源")
            .clicked()
        {
            panel_state.explorer_tab = ExplorerTab::Project;
            panel_state.explorer_search.clear();
        }
        if ui
            .selectable_label(panel_state.explorer_tab == ExplorerTab::Network, "网络")
            .clicked()
        {
            panel_state.explorer_tab = ExplorerTab::Network;
            panel_state.explorer_search.clear();
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("搜索");
        ui.add(
            egui::TextEdit::singleline(&mut panel_state.explorer_search)
                .hint_text(if panel_state.explorer_tab == ExplorerTab::Project {
                    "搜索工程资源"
                } else {
                    "搜索 ECU、报文或信号"
                })
                .desired_width(240.0),
        );
    });
    let query = panel_state.explorer_search.trim().to_lowercase();
    match panel_state.explorer_tab {
        ExplorerTab::Project => {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.strong("工程文件");
                egui::CollapsingHeader::new(format!("数据库 · {}", resources.len()))
                    .default_open(true)
                    .show(ui, |ui| {
                        let filtered: Vec<_> = resources
                            .iter()
                            .filter(|resource| {
                                resource_matches_search(
                                    resource,
                                    &panel_state.explorer_search,
                                    bindings,
                                    signal_groups,
                                )
                            })
                            .collect();
                        if filtered.is_empty() {
                            ui.label(if resources.is_empty() {
                                "尚未导入 DBC 文件"
                            } else {
                                "没有匹配的数据库"
                            });
                        }
                        for resource in filtered {
                            let bound_channels: Vec<_> = bindings
                                .iter()
                                .filter(|channel| channel.dbc_paths.contains(&resource.path))
                                .map(|channel| format!("CAN {}", channel.bus_id + 1))
                                .collect();
                            ui.horizontal(|ui| {
                                ui.label(&resource.name);
                                if !bound_channels.is_empty() {
                                    ui.small(bound_channels.join("、"));
                                }
                            });
                        }
                    });
                egui::CollapsingHeader::new("CAN 日志")
                    .default_open(true)
                    .show(ui, |ui| {
                        match state.session.project.config.can_log_path.as_deref() {
                            Some(path)
                                if path.to_lowercase().contains(&query) || query.is_empty() =>
                            {
                                ui.label(path);
                            }
                            Some(_) => {
                                ui.label("没有匹配的 CAN 日志");
                            }
                            None => {
                                ui.label("工程中尚未加载 CAN 日志");
                            }
                        }
                    });
                ui.separator();
                ui.strong("工作区");
                egui::CollapsingHeader::new("已打开面板")
                    .default_open(true)
                    .show(ui, |ui| {
                        let panels: Vec<_> = state
                            .panels
                            .iter()
                            .filter(|panel| {
                                panel.kind != canscope_app_core::PanelKind::Resource
                                    && (panel.visible || panel.minimized)
                                    && panel.title.to_lowercase().contains(&query)
                            })
                            .map(|panel| (panel.id, panel.title.clone(), panel.minimized))
                            .collect();
                        if panels.is_empty() {
                            ui.label("没有匹配的面板");
                        }
                        for (id, title, minimized) in panels {
                            if ui
                                .selectable_label(
                                    false,
                                    if minimized {
                                        format!("{title}（已最小化）")
                                    } else {
                                        title
                                    },
                                )
                                .clicked()
                            {
                                events.push(state.apply(Command::FocusPanel(id)));
                            }
                        }
                    });
            });
        }
        ExplorerTab::Network => {
            let matching: Vec<_> = signal_groups
                .iter()
                .filter(|group| signal_group_matches_search(group, &panel_state.explorer_search))
                .collect();
            if matching.is_empty() {
                ui.label(if signal_groups.is_empty() {
                    "尚未加载 DBC 网络"
                } else {
                    "没有匹配的网络资源"
                });
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for bus_id in 0..16 {
                    let bus_groups: Vec<_> = matching
                        .iter()
                        .copied()
                        .filter(|group| group.bus_id == bus_id)
                        .collect();
                    if bus_groups.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("CAN {}", bus_id + 1))
                        .default_open(!query.is_empty())
                        .show(ui, |ui| {
                            let mut by_sender = std::collections::BTreeMap::<String, Vec<_>>::new();
                            for group in bus_groups {
                                let sender = if group.sender.is_empty() {
                                    "未知 ECU"
                                } else {
                                    &group.sender
                                };
                                by_sender.entry(sender.to_string()).or_default().push(group);
                            }
                            for (sender, sender_groups) in by_sender {
                                egui::CollapsingHeader::new(sender)
                                    .default_open(!query.is_empty())
                                    .show(ui, |ui| {
                                        for group in sender_groups {
                                            egui::CollapsingHeader::new(format!(
                                                "{} · 0x{:X}",
                                                group.message_name, group.can_id
                                            ))
                                            .default_open(!query.is_empty())
                                            .show(
                                                ui,
                                                |ui| {
                                                    ui.small(format!("DBC · {}", group.dbc_name));
                                                    for signal in &group.signals {
                                                        let label = if signal.unit.is_empty() {
                                                            signal.name.clone()
                                                        } else {
                                                            format!(
                                                                "{} ({})",
                                                                signal.name, signal.unit
                                                            )
                                                        };
                                                        if ui
                                                            .selectable_label(false, label)
                                                            .clicked()
                                                        {
                                                            events.push(select_can_id_filter(
                                                                state,
                                                                group.can_id,
                                                            ));
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                    });
                            }
                        });
                }
            });
        }
    }
    events
}
