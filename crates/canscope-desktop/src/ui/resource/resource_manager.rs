use super::*;
use egui::{Align, Layout, RichText, Sense, UiBuilder, Vec2};
use std::path::Path;

pub(super) fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    bindings: &[ChannelBinding],
    network_messages: &[canscope_app_core::DbcNetworkMessage],
) -> Vec<Event> {
    let palette = crate::theme::palette(ui.ctx());
    let mut events = Vec::new();
    ui.horizontal(|ui| {
        ui.add(crate::ui::components::icon(ui, Lucide::FolderOpen, 16.0));
        ui.label(
            RichText::new(&state.session.project.config.name)
                .font(crate::theme::sans_font(13.0, 600))
                .color(palette.text_primary),
        );
    });
    ui.horizontal(|ui| {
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
    ui.horizontal(|ui| {
        ui.add(crate::ui::components::icon(ui, Lucide::Search, 14.0));
        let search_width = (ui.available_width() - 24.0).max(64.0);
        ui.add(
            egui::TextEdit::singleline(&mut panel_state.explorer_search)
                .hint_text(if panel_state.explorer_tab == ExplorerTab::Project {
                    "搜索工程资源"
                } else {
                    "搜索 ECU、报文或信号"
                })
                .desired_width(search_width),
        );
        if !panel_state.explorer_search.is_empty()
            && ui
                .add(egui::Button::image(Lucide::X.size(13.0).image()).frame_when_inactive(false))
                .on_hover_text("清除搜索")
                .clicked()
        {
            panel_state.explorer_search.clear();
        }
    });
    ui.separator();

    let query = panel_state.explorer_search.trim().to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("resource-manager-tree-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match panel_state.explorer_tab {
            ExplorerTab::Project => {
                render_project_tree(ui, state, panel_state, bindings, &query, &mut events)
            }
            ExplorerTab::Network => render_network_tree(
                ui,
                state,
                panel_state,
                bindings,
                network_messages,
                &query,
                &mut events,
            ),
        });
    events
}

fn render_project_tree(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    bindings: &[ChannelBinding],
    query: &str,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    section_label(ui, "工程文件");
    let databases = matching_database_bindings(bindings, query);
    let key = "project:databases";
    let clicked = tree_node(
        ui,
        key,
        Lucide::FolderOpen,
        "数据库",
        None,
        Some(&databases.len().to_string()),
        panel_state.expanded_nodes.contains(key),
        !query.is_empty(),
        |ui| {
            if databases.is_empty() {
                tree_empty(ui, "没有匹配的 DBC 文件");
            } else {
                for (bus_id, database_path) in &databases {
                    let name = path_basename(database_path);
                    let path = database_path.display().to_string();
                    tree_leaf(
                        ui,
                        Lucide::Database,
                        &name,
                        Some(&format!("CAN {}", bus_id + 1)),
                        Some("DBC"),
                        Some(&path),
                        false,
                        palette.text_primary,
                    );
                }
            }
        },
    );
    if clicked {
        toggle_node(&mut panel_state.expanded_nodes, key);
    }

    let trace_entries = state
        .session
        .project
        .config
        .playlist
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|entry| {
            query.is_empty()
                || entry.file_path.to_lowercase().contains(query)
                || path_basename(Path::new(&entry.file_path))
                    .to_lowercase()
                    .contains(query)
        })
        .collect::<Vec<_>>();
    let trace_count = state
        .session
        .project
        .config
        .playlist
        .as_ref()
        .map_or(0, Vec::len);
    let trace_count_label = trace_count.to_string();
    let key = "project:logs";
    let clicked = tree_node(
        ui,
        key,
        Lucide::FileText,
        "报文文件",
        None,
        Some(&trace_count_label),
        panel_state.expanded_nodes.contains(key),
        !query.is_empty(),
        |ui| {
            if !trace_entries.is_empty() {
                for entry in &trace_entries {
                    let path = &entry.file_path;
                    tree_leaf(
                        ui,
                        Lucide::FileText,
                        &path_basename(Path::new(path)),
                        Some(path),
                        None,
                        Some(path),
                        false,
                        palette.text_primary,
                    );
                }
            } else {
                tree_empty(
                    ui,
                    if trace_count > 0 {
                        "没有匹配的报文文件"
                    } else {
                        "工程中尚未加载报文文件"
                    },
                );
            }
        },
    );
    if clicked {
        toggle_node(&mut panel_state.expanded_nodes, key);
    }

    ui.add_space(8.0);
    section_label(ui, "工作区");
    let panels: Vec<_> = state
        .panels
        .iter()
        .filter(|panel| {
            panel.kind != canscope_app_core::PanelKind::Resource
                && (panel.visible || panel.minimized)
                && panel.title.to_lowercase().contains(query)
        })
        .map(|panel| (panel.id, panel.title.clone(), panel.minimized))
        .collect();
    let key = "project:workspace";
    let clicked = tree_node(
        ui,
        key,
        Lucide::PanelsTopLeft,
        "已打开面板",
        None,
        Some(&panels.len().to_string()),
        panel_state.expanded_nodes.contains(key),
        !query.is_empty(),
        |ui| {
            if panels.is_empty() {
                tree_empty(ui, "没有匹配的面板");
            } else {
                for (id, title, minimized) in &panels {
                    let color = if *minimized {
                        palette.text_muted
                    } else {
                        palette.text_primary
                    };
                    if tree_leaf(
                        ui,
                        Lucide::PanelsTopLeft,
                        title,
                        None,
                        Some(if *minimized { "已最小化" } else { "" }),
                        None,
                        true,
                        color,
                    ) {
                        events.push(state.apply(Command::FocusPanel(*id)));
                    }
                }
            }
        },
    );
    if clicked {
        toggle_node(&mut panel_state.expanded_nodes, key);
    }
}

fn render_network_tree(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    bindings: &[ChannelBinding],
    network_messages: &[canscope_app_core::DbcNetworkMessage],
    query: &str,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let messages: Vec<_> = network_messages
        .iter()
        .filter(|message| {
            network_message_matches_search(message, query)
                || message
                    .signals
                    .iter()
                    .any(|signal| network_signal_matches_search(signal, query))
        })
        .collect();
    if messages.is_empty() {
        let has_bound_dbc = bindings
            .iter()
            .any(|channel| channel.enabled && !channel.dbc_paths.is_empty());
        tree_empty(
            ui,
            if !network_messages.is_empty() {
                "没有匹配的网络资源"
            } else if has_bound_dbc {
                "已加载的 DBC 中没有可显示的报文"
            } else {
                "尚未加载 DBC"
            },
        );
        return;
    }

    let key = "network:root";
    let clicked = tree_node(
        ui,
        key,
        Lucide::Database,
        "CAN 网络",
        None,
        Some(&format!("{} 条报文", messages.len())),
        panel_state.expanded_nodes.contains(key),
        !query.is_empty(),
        |ui| {
            let mut messages_by_bus = std::collections::BTreeMap::<u8, Vec<_>>::new();
            for message in &messages {
                messages_by_bus
                    .entry(message.bus_id)
                    .or_default()
                    .push(*message);
            }
            for (bus_id, bus_messages) in messages_by_bus {
                let bus_key = format!("network:bus:{bus_id}");
                let bus_clicked = tree_node(
                    ui,
                    &bus_key,
                    Lucide::Radio,
                    &format!("CAN {}", bus_id + 1),
                    None,
                    Some(&bus_messages.len().to_string()),
                    panel_state.expanded_nodes.contains(&bus_key),
                    !query.is_empty(),
                    |ui| {
                        let mut messages_by_sender =
                            std::collections::BTreeMap::<String, Vec<_>>::new();
                        for message in &bus_messages {
                            let sender = if message.sender.is_empty() {
                                "Unknown"
                            } else {
                                &message.sender
                            };
                            messages_by_sender
                                .entry(sender.to_string())
                                .or_default()
                                .push(*message);
                        }
                        for (sender, sender_messages) in messages_by_sender {
                            let sender_key = format!("network:bus:{bus_id}:ecu:{sender}");
                            let sender_clicked = tree_node(
                                ui,
                                &sender_key,
                                Lucide::Cpu,
                                &sender,
                                None,
                                Some(&sender_messages.len().to_string()),
                                panel_state.expanded_nodes.contains(&sender_key),
                                !query.is_empty(),
                                |ui| {
                                    for message in &sender_messages {
                                        let message_key = format!(
                                            "network:bus:{bus_id}:ecu:{sender}:message:{}:{}",
                                            message.can_id, message.is_extended
                                        );
                                        let message_matches =
                                            network_message_matches_search(message, query);
                                        let visible_signals: Vec<_> = message
                                            .signals
                                            .iter()
                                            .filter(|signal| {
                                                message_matches
                                                    || network_signal_matches_search(signal, query)
                                            })
                                            .collect();
                                        let message_meta = format!(
                                            "0x{:X} {} · DLC {}",
                                            message.can_id,
                                            if message.is_extended { "EXT" } else { "STD" },
                                            message.dlc
                                        );
                                        let signal_count =
                                            format!("{} 信号", message.signals.len());
                                        let message_clicked = tree_node(
                                            ui,
                                            &message_key,
                                            Lucide::Radio,
                                            &message.name,
                                            Some(&message_meta),
                                            Some(&signal_count),
                                            panel_state.expanded_nodes.contains(&message_key),
                                            !query.is_empty(),
                                            |ui| {
                                                if visible_signals.is_empty() {
                                                    tree_empty(
                                                        ui,
                                                        if message.signals.is_empty() {
                                                            "此报文没有信号"
                                                        } else {
                                                            "此报文没有匹配的信号"
                                                        },
                                                    );
                                                }
                                                for signal in &visible_signals {
                                                    let meta = if signal.unit.is_empty() {
                                                        format!(
                                                            "{}:{}",
                                                            signal.start_bit, signal.bit_length
                                                        )
                                                    } else {
                                                        signal.unit.clone()
                                                    };
                                                    if tree_leaf(
                                                        ui,
                                                        Lucide::Activity,
                                                        &signal.name,
                                                        Some(&meta),
                                                        None,
                                                        None,
                                                        true,
                                                        palette.text_primary,
                                                    ) {
                                                        events.push(select_can_id_filter(
                                                            state,
                                                            message.can_id,
                                                        ));
                                                    }
                                                }
                                            },
                                        );
                                        if message_clicked {
                                            toggle_node(
                                                &mut panel_state.expanded_nodes,
                                                &message_key,
                                            );
                                        }
                                    }
                                },
                            );
                            if sender_clicked {
                                toggle_node(&mut panel_state.expanded_nodes, &sender_key);
                            }
                        }
                    },
                );
                if bus_clicked {
                    toggle_node(&mut panel_state.expanded_nodes, &bus_key);
                }
            }
        },
    );
    if clicked {
        toggle_node(&mut panel_state.expanded_nodes, key);
    }
}

fn tree_node(
    ui: &mut Ui,
    key: &str,
    icon: Lucide,
    label: &str,
    meta: Option<&str>,
    badge: Option<&str>,
    stored_open: bool,
    force_open: bool,
    add_body: impl FnOnce(&mut Ui),
) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let response = tree_row(
        ui,
        Some(if force_open { true } else { stored_open }),
        icon,
        label,
        meta,
        badge,
        palette.text_primary,
        true,
    );
    let clicked = response.clicked();
    let open = force_open || if clicked { !stored_open } else { stored_open };
    if open {
        ui.indent(ui.make_persistent_id(key), add_body);
    }
    clicked
}

fn tree_leaf(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    meta: Option<&str>,
    badge: Option<&str>,
    tooltip: Option<&str>,
    interactive: bool,
    color: egui::Color32,
) -> bool {
    let response = tree_row(ui, None, icon, label, meta, badge, color, interactive);
    if let Some(tooltip) = tooltip {
        response.clone().on_hover_text(tooltip);
    }
    if interactive {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.to_string()));
        response.clicked()
    } else {
        false
    }
}

fn tree_row(
    ui: &mut Ui,
    expanded: Option<bool>,
    icon: Lucide,
    label: &str,
    meta: Option<&str>,
    badge: Option<&str>,
    color: egui::Color32,
    interactive: bool,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), sense);
    if interactive && response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.bg_tertiary);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            2.0,
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |row| {
            row.spacing_mut().item_spacing.x = 5.0;
            if let Some(open) = expanded {
                row.add(crate::ui::components::icon(
                    row,
                    if open {
                        Lucide::ChevronDown
                    } else {
                        Lucide::ChevronRight
                    },
                    14.0,
                ));
            }
            row.add(crate::ui::components::icon(row, icon, 14.0));
            row.add(
                egui::Label::new(
                    RichText::new(label)
                        .font(crate::theme::sans_font(11.0, 500))
                        .color(color),
                )
                .truncate(),
            );
            row.with_layout(Layout::right_to_left(Align::Center), |right| {
                if let Some(badge) = badge.filter(|badge| !badge.is_empty()) {
                    right.label(
                        RichText::new(badge)
                            .font(crate::theme::sans_font(9.0, 400))
                            .color(palette.text_muted),
                    );
                }
                if let Some(meta) = meta {
                    right.label(
                        RichText::new(meta)
                            .font(crate::theme::mono_font(9.0, 400))
                            .color(palette.text_secondary),
                    );
                }
            });
        },
    );
    ui.advance_cursor_after_rect(rect);
    response
}

fn section_label(ui: &mut Ui, label: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.add_space(6.0);
    ui.label(
        RichText::new(label)
            .font(crate::theme::sans_font(10.0, 600))
            .color(palette.text_muted),
    );
}

fn tree_empty(ui: &mut Ui, label: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.label(
        RichText::new(label)
            .font(crate::theme::sans_font(11.0, 400))
            .color(palette.text_muted),
    );
}

fn toggle_node(expanded_nodes: &mut std::collections::BTreeSet<String>, key: &str) {
    if !expanded_nodes.remove(key) {
        expanded_nodes.insert(key.to_string());
    }
}

fn matching_database_bindings<'a>(
    bindings: &'a [ChannelBinding],
    search: &str,
) -> Vec<(u8, &'a Path)> {
    bindings
        .iter()
        .flat_map(|binding| {
            binding
                .dbc_paths
                .iter()
                .map(move |path| (binding.bus_id, path.as_path()))
        })
        .filter(|(bus_id, path)| {
            search.is_empty()
                || path.to_string_lossy().to_lowercase().contains(search)
                || path_basename(path).to_lowercase().contains(search)
                || format!("can {}", bus_id + 1).contains(search)
        })
        .collect()
}

fn path_basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_database_entries_are_listed_per_channel_binding_and_path() {
        let bindings = vec![
            ChannelBinding {
                bus_id: 0,
                enabled: true,
                dbc_paths: vec![PathBuf::from("engine.dbc"), PathBuf::from("body.dbc")],
            },
            ChannelBinding {
                bus_id: 1,
                enabled: false,
                dbc_paths: vec![PathBuf::from("engine.dbc")],
            },
            ChannelBinding::new(2),
        ];

        let all_entries = matching_database_bindings(&bindings, "");
        assert_eq!(all_entries.len(), 3);
        assert_eq!(
            matching_database_bindings(&bindings, "can 2"),
            vec![(1, Path::new("engine.dbc"))]
        );
        assert_eq!(
            matching_database_bindings(&bindings, "body"),
            vec![(0, Path::new("body.dbc"))]
        );
    }
}
