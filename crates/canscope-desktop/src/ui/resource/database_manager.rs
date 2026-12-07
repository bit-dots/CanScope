use super::*;
use canscope_dbc::DbcMessage;
use egui::{Align, Align2, Layout, RichText, Sense, Ui, UiBuilder, Vec2};
use egui_lucide::Lucide;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

pub(super) fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    error: Option<&str>,
    dialog_size: Vec2,
    close_dialog: &mut bool,
) -> Vec<Event> {
    let mut events = Vec::new();
    sync_channel_draft(panel_state, bindings, conflict);
    let can_edit = state.session.playback.state == PlaybackStatus::Stopped;

    let origin = ui.available_rect_before_wrap().min;
    let section_rect = |top: f32, height: f32| {
        egui::Rect::from_min_size(
            egui::pos2(origin.x, origin.y + top),
            Vec2::new(dialog_size.x, height),
        )
    };
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(section_rect(0.0, 36.0))
            .layout(Layout::top_down(Align::Min)),
        |titlebar| render_titlebar(titlebar, close_dialog),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(section_rect(36.0, 38.0))
            .layout(Layout::top_down(Align::Min)),
        |toolbar| {
            render_toolbar(
                toolbar,
                state,
                panel_state,
                resources,
                can_edit,
                &mut events,
            )
        },
    );
    let content_height = (dialog_size.y - 36.0 - 38.0 - 28.0).max(0.0);
    let content_rect = section_rect(74.0, content_height);
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(content_rect)
            .layout(Layout::top_down(Align::Min)),
        |content| {
            render_content(
                content,
                content_rect,
                state,
                panel_state,
                resources,
                resource_messages,
                resource_nodes,
                can_edit,
                &mut events,
            );
        },
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(section_rect(dialog_size.y - 28.0, 28.0))
            .layout(Layout::top_down(Align::Min)),
        |statusbar| render_statusbar(statusbar, panel_state, resources, can_edit, error),
    );

    events
}

fn render_titlebar(ui: &mut Ui, close_dialog: &mut bool) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(14.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |titlebar| {
            titlebar.add(crate::ui::components::icon(
                titlebar,
                Lucide::Database,
                14.0,
            ));
            titlebar.label(
                RichText::new("数据库")
                    .font(crate::theme::sans_font(12.0, 600))
                    .color(palette.text_secondary),
            );
            titlebar.with_layout(Layout::right_to_left(Align::Center), |titlebar| {
                if crate::ui::components::icon_button_ghost_with_color(
                    titlebar,
                    Lucide::X,
                    14.0,
                    palette.text_secondary,
                    "关闭",
                    palette.bg_tertiary,
                    egui::Stroke::NONE,
                )
                .clicked()
                {
                    *close_dialog = true;
                }
                crate::ui::components::icon_button_ghost_with_color(
                    titlebar,
                    Lucide::CircleQuestionMark,
                    14.0,
                    palette.text_secondary,
                    "帮助",
                    palette.bg_tertiary,
                    egui::Stroke::NONE,
                )
                .on_hover_ui(|ui| {
                    ui.label("在此管理工程中的数据库资源。导入文件不会自动绑定通道。");
                    ui.label("选中文件后可移除、刷新或查看属性。");
                });
            });
        },
    );
}

fn render_toolbar(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    can_edit: bool,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |toolbar| {
            if toolbar
                .add_enabled_ui(can_edit, |toolbar| {
                    crate::ui::components::icon_button_ghost_with_color(
                        toolbar,
                        Lucide::FilePlus,
                        16.0,
                        palette.text_secondary,
                        "添加文件",
                        palette.bg_tertiary,
                        egui::Stroke::NONE,
                    )
                })
                .inner
                .clicked()
            {
                events.push(state.apply(Command::Dbc(DbcCommand::OpenFileDialog)));
            }
            if toolbar
                .add_enabled_ui(
                    can_edit && !panel_state.selected_resources.is_empty(),
                    |toolbar| {
                        crate::ui::components::icon_button_ghost_with_color(
                            toolbar,
                            Lucide::FileX,
                            16.0,
                            palette.text_secondary,
                            "移除选中文件",
                            palette.bg_tertiary,
                            egui::Stroke::NONE,
                        )
                    },
                )
                .inner
                .clicked()
            {
                panel_state.confirm_remove =
                    Some(panel_state.selected_resources.iter().cloned().collect());
            }
            toolbar.add_enabled_ui(false, |toolbar| {
                crate::ui::components::icon_button_ghost_with_color(
                    toolbar,
                    Lucide::RefreshCw,
                    16.0,
                    palette.text_muted,
                    "刷新功能暂未支持",
                    palette.bg_tertiary,
                    egui::Stroke::NONE,
                )
            });
            toolbar_separator(toolbar);
            if toolbar
                .add_enabled_ui(panel_state.selected_resources.len() == 1, |toolbar| {
                    crate::ui::components::icon_button_ghost_with_color(
                        toolbar,
                        Lucide::Info,
                        16.0,
                        palette.text_secondary,
                        "属性",
                        palette.bg_tertiary,
                        egui::Stroke::NONE,
                    )
                })
                .inner
                .clicked()
            {
                panel_state.database_properties_open = !panel_state.database_properties_open;
            }
            toolbar_separator(toolbar);
            if toolbar
                .add_enabled_ui(can_edit && !resources.is_empty(), |toolbar| {
                    crate::ui::components::icon_button_ghost_with_color(
                        toolbar,
                        Lucide::Trash,
                        16.0,
                        palette.text_secondary,
                        "清空全部",
                        palette.bg_tertiary,
                        egui::Stroke::NONE,
                    )
                })
                .inner
                .clicked()
            {
                panel_state.confirm_remove = Some(
                    resources
                        .iter()
                        .map(|resource| resource.path.clone())
                        .collect(),
                );
            }
            if !resources.is_empty() {
                toolbar_separator(toolbar);
                toolbar.label(
                    RichText::new(format!("{} 个文件", resources.len()))
                        .font(crate::theme::sans_font(11.0, 400))
                        .color(palette.text_secondary),
                );
            }
        },
    );
}

fn toolbar_separator(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(11.0, 20.0), Sense::hover());
    let center_x = rect.center().x;
    ui.painter().line_segment(
        [
            egui::pos2(center_x, rect.top()),
            egui::pos2(center_x, rect.bottom()),
        ],
        egui::Stroke::new(1.0, palette.border),
    );
}

fn render_content(
    ui: &mut Ui,
    content_rect: egui::Rect,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    can_edit: bool,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    if resources.is_empty() {
        let center = content_rect.center();
        let font = crate::theme::sans_font(13.0, 400);
        let text_color = palette.text_muted;
        let lead = "暂无文件，点击";
        let tail = "添加";
        let lead_width = ui
            .painter()
            .layout_no_wrap(lead.to_owned(), font.clone(), text_color)
            .size()
            .x;
        let tail_width = ui
            .painter()
            .layout_no_wrap(tail.to_owned(), font.clone(), text_color)
            .size()
            .x;
        let row_width = lead_width + 12.0 + tail_width + 2.0;
        let icon_rect =
            egui::Rect::from_center_size(center + egui::vec2(0.0, -14.0), Vec2::splat(24.0));
        let row_rect = egui::Rect::from_min_size(
            egui::pos2(center.x - row_width / 2.0, center.y + 6.0),
            Vec2::new(row_width, 20.0),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(icon_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.add(
                    Lucide::File
                        .size(24.0)
                        .color(palette.text_muted.gamma_multiply(0.25))
                        .stroke_width(1.2),
                );
            },
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                ui.label(RichText::new(lead).font(font.clone()).color(text_color));
                ui.add(
                    Lucide::FilePlus
                        .size(12.0)
                        .color(palette.accent)
                        .stroke_width(2.0),
                );
                ui.label(RichText::new(tail).font(font).color(text_color));
            },
        );
        return;
    }

    let selected_resource = (panel_state.selected_resources.len() == 1)
        .then(|| panel_state.selected_resources.iter().next())
        .flatten()
        .and_then(|path| resources.iter().find(|resource| &resource.path == path));
    if selected_resource.is_none() {
        panel_state.database_properties_open = false;
    }
    let show_properties = panel_state.database_properties_open && selected_resource.is_some();
    let properties_width = if show_properties { 220.0 } else { 0.0 };
    let separator_width = if show_properties { 1.0 } else { 0.0 };
    let table_width = (content_rect.width() - properties_width - separator_width).max(0.0);
    let table_rect = egui::Rect::from_min_size(
        content_rect.min,
        Vec2::new(table_width, content_rect.height()),
    );
    let mut table = ui.new_child(
        UiBuilder::new()
            .max_rect(table_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    render_table(
        &mut table,
        state,
        panel_state,
        resources,
        resource_messages,
        resource_nodes,
        can_edit,
        events,
    );
    if show_properties {
        let sidebar_rect = egui::Rect::from_min_size(
            egui::pos2(table_rect.right() + separator_width, content_rect.top()),
            Vec2::new(properties_width, content_rect.height()),
        );
        ui.painter().line_segment(
            [
                egui::pos2(table_rect.right(), content_rect.top()),
                egui::pos2(table_rect.right(), content_rect.bottom()),
            ],
            egui::Stroke::new(1.0, palette.border),
        );
        let mut sidebar = ui.new_child(
            UiBuilder::new()
                .max_rect(sidebar_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        render_properties(
            &mut sidebar,
            panel_state,
            selected_resource.expect("selected resource exists"),
        );
    }
}

fn render_table(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    can_edit: bool,
    events: &mut Vec<Event>,
) {
    render_table_header(ui);
    if let Some(paths) = panel_state.confirm_remove.clone() {
        ui.horizontal(|ui| {
            ui.label(format!("移除 {} 个数据库文件并解除其绑定？", paths.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(can_edit, egui::Button::new("确认移除"))
                    .clicked()
                {
                    remove_resources(state, &mut panel_state.channels, &paths, events);
                    panel_state.selected_resources.clear();
                    panel_state.last_selected_resource = None;
                    panel_state
                        .database_expanded_paths
                        .retain(|path| !paths.contains(path));
                    panel_state.confirm_remove = None;
                }
                if ui.button("取消").clicked() {
                    panel_state.confirm_remove = None;
                }
            });
        });
    }

    egui::ScrollArea::vertical()
        .id_salt("database-manager-resources")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for resource in resources {
                render_resource_row(
                    ui,
                    state,
                    panel_state,
                    resource,
                    resources,
                    resource_messages,
                    resource_nodes,
                    can_edit,
                    events,
                );
            }
        });
}

fn render_table_header(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(2.0, palette.border),
    );

    let (name_rect, type_rect, channel_rect) = column_rects(rect);
    for (cell, text) in [
        (name_rect, "文件名"),
        (type_rect, "类型"),
        (channel_rect, "通道"),
    ] {
        let mut header_cell = ui.new_child(
            UiBuilder::new()
                .max_rect(cell.shrink2(Vec2::new(10.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        header_cell.label(
            RichText::new(text)
                .font(crate::theme::sans_font(12.0, 600))
                .color(palette.text_secondary),
        );
    }
    paint_column_dividers(ui, rect, name_rect.right(), type_rect.right());
}

fn render_resource_row(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resource: &DbcResource,
    resources: &[DbcResource],
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    can_edit: bool,
    events: &mut Vec<Event>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let width = ui.available_width();
    let (row_rect, row_response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let selected = panel_state.selected_resources.contains(&resource.path);
    let hovered = ui.ctx().input(|input| {
        input
            .pointer
            .hover_pos()
            .is_some_and(|position| row_rect.contains(position))
    });
    let fill = if selected {
        palette.accent.gamma_multiply(0.14)
    } else if hovered {
        palette.bg_tertiary
    } else {
        palette.bg_secondary
    };
    ui.painter()
        .rect_filled(row_rect, egui::CornerRadius::ZERO, fill);
    ui.painter().line_segment(
        [row_rect.left_bottom(), row_rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border.gamma_multiply(0.6)),
    );
    if selected {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(row_rect.min, Vec2::new(2.0, row_rect.height())),
            0.0,
            palette.accent,
        );
    }
    row_response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("选择 {}", resource.name))
    });

    let (name_rect, type_rect, channel_rect) = column_rects(row_rect);
    let mut name_cell = ui.new_child(
        UiBuilder::new()
            .max_rect(name_rect.shrink2(Vec2::new(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    name_cell.spacing_mut().item_spacing.x = 5.0;
    let expanded = panel_state.database_expanded_paths.contains(&resource.path);
    let disclosure_icon = if expanded {
        Lucide::ChevronDown
    } else {
        Lucide::ChevronRight
    };
    let expand_response = name_cell
        .add_enabled(
            resource.loaded,
            egui::Button::image(disclosure_icon.size(14.0).image())
                .frame(false)
                .min_size(Vec2::new(20.0, 20.0)),
        )
        .on_hover_text(if expanded { "折叠" } else { "展开" });
    expand_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            resource.loaded,
            format!(
                "{} {}",
                if expanded { "折叠" } else { "展开" },
                resource.name
            ),
        )
    });
    if expand_response.clicked() {
        if expanded {
            panel_state.database_expanded_paths.remove(&resource.path);
        } else {
            panel_state
                .database_expanded_paths
                .insert(resource.path.clone());
        }
    }
    name_cell.add(crate::ui::components::icon(ui, Lucide::File, 14.0));
    name_cell.add(
        egui::Label::new(
            RichText::new(&resource.name)
                .font(crate::theme::sans_font(13.0, 500))
                .color(palette.text_primary),
        )
        .truncate(),
    );

    let mut type_cell = ui.new_child(
        UiBuilder::new()
            .max_rect(type_rect.shrink2(Vec2::new(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let is_ldf = resource
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ldf"));
    let (file_type, badge_color, text_color) = if is_ldf {
        ("LDF", palette.text_secondary, palette.text_secondary)
    } else {
        ("DBC", palette.accent, palette.accent)
    };
    egui::Frame::new()
        .fill(badge_color.gamma_multiply(0.16))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(&mut type_cell, |ui| {
            ui.label(
                RichText::new(file_type)
                    .font(crate::theme::sans_font(10.0, 600))
                    .color(text_color),
            );
        });

    let mut channel_cell = ui.new_child(
        UiBuilder::new()
            .max_rect(channel_rect.shrink2(Vec2::new(6.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let bound_channels: Vec<_> = panel_state
        .channels
        .iter()
        .filter(|channel| channel.dbc_paths.contains(&resource.path))
        .map(|channel| format!("CAN {}", channel.bus_id + 1))
        .collect();
    let channel_label = if bound_channels.is_empty() {
        "未绑定".to_owned()
    } else {
        bound_channels.join(", ")
    };
    let mut binding_updates = Vec::new();
    channel_cell.add_enabled_ui(can_edit, |ui| {
        let response = egui::ComboBox::from_id_salt(("database-channel", &resource.path))
            .selected_text(
                RichText::new(channel_label)
                    .font(crate::theme::sans_font(11.0, 400))
                    .color(palette.text_primary),
            )
            .width((channel_rect.width() - 12.0).max(80.0))
            .show_ui(ui, |ui| {
                if panel_state.channels.is_empty() {
                    ui.label("无可用通道");
                } else {
                    for channel in &mut panel_state.channels {
                        let mut bound = channel.dbc_paths.contains(&resource.path);
                        if ui
                            .checkbox(&mut bound, format!("CAN {}", channel.bus_id + 1))
                            .changed()
                        {
                            if bound {
                                channel.dbc_paths.push(resource.path.clone());
                            } else {
                                channel.dbc_paths.retain(|path| path != &resource.path);
                            }
                            binding_updates.push((
                                channel.bus_id,
                                channel.enabled,
                                channel.dbc_paths.clone(),
                            ));
                        }
                    }
                }
            })
            .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::ComboBox,
                ui.is_enabled(),
                format!("通道: {}", resource.name),
            )
        });
    });
    for (bus_id, enabled, paths) in binding_updates {
        events.push(state.apply(Command::Dbc(DbcCommand::SetChannelBindings {
            bus_id,
            enabled,
            paths,
        })));
    }

    paint_column_dividers(ui, row_rect, name_rect.right(), type_rect.right());
    if row_response.clicked() {
        let modifiers = ui.input(|input| input.modifiers);
        select_resource(panel_state, resources, &resource.path, modifiers);
    }

    if panel_state.database_expanded_paths.contains(&resource.path) {
        render_resource_details(ui, resource, resource_messages, resource_nodes, panel_state);
    }
}

fn render_resource_details(
    ui: &mut Ui,
    resource: &DbcResource,
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    panel_state: &mut ResourcePanelState,
) {
    let palette = crate::theme::palette(ui.ctx());
    let messages = resource_messages
        .get(&resource.path)
        .copied()
        .unwrap_or(&[]);
    let mut messages_by_node = BTreeMap::<String, Vec<&DbcMessage>>::new();
    for message in messages {
        messages_by_node
            .entry(message.sender.clone())
            .or_default()
            .push(message);
    }
    let mut nodes: Vec<_> = resource_nodes
        .get(&resource.path)
        .copied()
        .unwrap_or(&[])
        .iter()
        .map(|name| {
            (
                name.clone(),
                messages_by_node.remove(name).unwrap_or_default(),
            )
        })
        .collect();
    nodes.extend(messages_by_node);

    if let Some(error) = &resource.error {
        ui.label(RichText::new(error).color(palette.error));
        return;
    }
    let messages_key = format!("{}:messages", resource.path.display());
    let messages_expanded = panel_state
        .database_expanded_sections
        .contains(&messages_key);
    if render_detail_section_header(ui, "Messages", messages.len(), messages_expanded) {
        toggle_tree_key(
            &mut panel_state.database_expanded_sections,
            messages_key.clone(),
        );
    }
    if messages_expanded {
        if messages.is_empty() {
            tree_detail_empty(ui, "此 DBC 中没有报文");
        }
        for message in messages {
            let key = format!(
                "{}:messages:{}:{}",
                resource.path.display(),
                message.can_id,
                message.is_extended
            );
            render_detail_message(ui, message, key, 0.0, true, panel_state);
        }
    }

    if !nodes.is_empty() {
        let nodes_key = format!("{}:nodes", resource.path.display());
        let nodes_expanded = panel_state.database_expanded_sections.contains(&nodes_key);
        if render_detail_section_header(ui, "Network nodes", nodes.len(), nodes_expanded) {
            toggle_tree_key(
                &mut panel_state.database_expanded_sections,
                nodes_key.clone(),
            );
        }
        if nodes_expanded {
            for (node_name, node_messages) in nodes {
                let node_key = format!("{}:node:{}", resource.path.display(), node_name);
                let node_expanded = panel_state.database_expanded_nodes.contains(&node_key);
                let signal_count: usize = node_messages
                    .iter()
                    .map(|message| message.signals.len())
                    .sum();
                if render_detail_node(
                    ui,
                    &node_name,
                    node_messages.len(),
                    signal_count,
                    node_expanded,
                ) {
                    toggle_tree_key(&mut panel_state.database_expanded_nodes, node_key.clone());
                }
                if node_expanded {
                    for message in node_messages {
                        let message_key = format!(
                            "{}:node:{}:message:{}:{}",
                            resource.path.display(),
                            node_name,
                            message.can_id,
                            message.is_extended
                        );
                        render_detail_message(ui, message, message_key, 20.0, false, panel_state);
                    }
                }
            }
        }
    }
}

fn render_detail_section_header(ui: &mut Ui, title: &str, count: usize, expanded: bool) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(20.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.add(crate::ui::components::icon(
        ui,
        if expanded {
            Lucide::ChevronDown
        } else {
            Lucide::ChevronRight
        },
        12.0,
    ));
    row.add(crate::ui::components::icon(ui, Lucide::Layers, 12.0));
    row.label(
        RichText::new(title)
            .font(crate::theme::sans_font(11.0, 600))
            .color(palette.text_secondary),
    );
    row.with_layout(Layout::right_to_left(Align::Center), |row| {
        row.label(
            RichText::new(count.to_string())
                .font(crate::theme::mono_font(10.0, 400))
                .color(palette.text_muted),
        );
    });
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title} ({count})"))
    });
    response.clicked()
}

fn render_detail_node(
    ui: &mut Ui,
    name: &str,
    message_count: usize,
    signal_count: usize,
    expanded: bool,
) -> bool {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(30.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    if message_count == 0 {
        reserve_disclosure_slot(&mut row);
    } else {
        row.add(crate::ui::components::icon(
            ui,
            if expanded {
                Lucide::ChevronDown
            } else {
                Lucide::ChevronRight
            },
            12.0,
        ));
    }
    row.add(crate::ui::components::icon(ui, Lucide::Cpu, 12.0));
    row.label(
        RichText::new(name)
            .font(crate::theme::sans_font(12.0, 600))
            .color(palette.text_primary),
    );
    row.with_layout(Layout::right_to_left(Align::Center), |row| {
        row.label(
            RichText::new(format!("{message_count} msgs · {signal_count} sigs"))
                .font(crate::theme::sans_font(10.0, 400))
                .color(palette.text_muted),
        );
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, message_count > 0, name));
    response.clicked() && message_count > 0
}

fn render_detail_message(
    ui: &mut Ui,
    message: &DbcMessage,
    key: String,
    indent: f32,
    include_sender: bool,
    panel_state: &mut ResourcePanelState,
) {
    let palette = crate::theme::palette(ui.ctx());
    let expanded = panel_state.database_expanded_messages.contains(&key);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(30.0 + indent, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    if message.signals.is_empty() {
        reserve_disclosure_slot(&mut row);
    } else {
        row.add(crate::ui::components::icon(
            ui,
            if expanded {
                Lucide::ChevronDown
            } else {
                Lucide::ChevronRight
            },
            12.0,
        ));
    }
    row.add(crate::ui::components::icon(ui, Lucide::Mail, 12.0));
    row.label(
        RichText::new(&message.name)
            .font(crate::theme::sans_font(12.0, 600))
            .color(palette.text_primary),
    );
    let sender = if include_sender && !message.sender.is_empty() {
        format!(" · {}", message.sender)
    } else {
        String::new()
    };
    row.label(
        RichText::new(format!(
            "(0x{:X} {} · DLC {}{})",
            message.can_id,
            if message.is_extended { "EXT" } else { "STD" },
            message.dlc,
            sender
        ))
        .font(crate::theme::mono_font(11.0, 400))
        .color(palette.accent),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, message.name.clone()));
    if response.clicked() && !message.signals.is_empty() {
        toggle_tree_key(&mut panel_state.database_expanded_messages, key);
    }

    if expanded {
        for signal in &message.signals {
            let (signal_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
            let range = match (signal.min, signal.max) {
                (Some(min), Some(max)) => format!(" {min}..{max}"),
                _ => String::new(),
            };
            ui.painter().text(
                egui::pos2(signal_rect.left() + 58.0 + indent, signal_rect.center().y),
                Align2::LEFT_CENTER,
                format!(
                    "{}  [{}|{}] {}{}",
                    signal.name,
                    signal.start_bit,
                    signal.bit_length,
                    match signal.byte_order {
                        canscope_dbc::ByteOrder::Intel => "Intel",
                        canscope_dbc::ByteOrder::Motorola => "Motorola",
                    },
                    range
                ),
                crate::theme::sans_font(11.0, 500),
                palette.text_primary,
            );
            if !signal.unit.is_empty() {
                ui.painter().text(
                    egui::pos2(signal_rect.right() - 20.0, signal_rect.center().y),
                    Align2::RIGHT_CENTER,
                    &signal.unit,
                    crate::theme::sans_font(10.0, 400),
                    palette.text_secondary,
                );
            }
        }
    }
}

fn reserve_disclosure_slot(ui: &mut Ui) {
    ui.add(crate::ui::components::icon_with_color(
        Lucide::ChevronRight,
        12.0,
        egui::Color32::TRANSPARENT,
    ));
}

fn tree_detail_empty(ui: &mut Ui, text: &str) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    ui.painter().text(
        egui::pos2(rect.left() + 44.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        crate::theme::sans_font(11.0, 400),
        palette.text_muted,
    );
}

fn toggle_tree_key(keys: &mut std::collections::BTreeSet<String>, key: String) {
    if !keys.remove(&key) {
        keys.insert(key);
    }
}

fn render_properties(ui: &mut Ui, panel_state: &mut ResourcePanelState, resource: &DbcResource) {
    let palette = crate::theme::palette(ui.ctx());
    let (header_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
    ui.painter()
        .rect_filled(header_rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [header_rect.left_bottom(), header_rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    let mut header = ui.new_child(
        UiBuilder::new()
            .max_rect(header_rect.shrink2(Vec2::new(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    header.label(
        RichText::new("文件属性")
            .font(crate::theme::sans_font(11.0, 600))
            .color(palette.text_secondary),
    );
    header.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if crate::ui::components::icon_button_ghost_with_color(
            ui,
            Lucide::X,
            12.0,
            palette.text_secondary,
            "关闭属性面板",
            palette.bg_tertiary,
            egui::Stroke::NONE,
        )
        .clicked()
        {
            panel_state.database_properties_open = false;
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("database-properties")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.add(crate::ui::components::icon(ui, Lucide::File, 28.0));
                    ui.label(
                        RichText::new(&resource.name)
                            .font(crate::theme::sans_font(15.0, 600))
                            .color(palette.text_primary),
                    );
                });
                ui.add_space(16.0);
                property_label(ui, "类型");
                ui.label(resource_type(&resource.path));
                property_label(ui, "绑定通道");
                let channels: Vec<_> = panel_state
                    .channels
                    .iter()
                    .filter(|channel| channel.dbc_paths.contains(&resource.path))
                    .map(|channel| format!("CAN {}", channel.bus_id + 1))
                    .collect();
                ui.label(if channels.is_empty() {
                    "未绑定".to_owned()
                } else {
                    channels.join(", ")
                });
                property_label(ui, "状态");
                ui.label(if let Some(error) = &resource.error {
                    RichText::new(error).color(palette.error)
                } else if resource.loaded {
                    RichText::new("已加载").color(palette.text_primary)
                } else {
                    RichText::new("加载中…").color(palette.text_secondary)
                });
                property_label(ui, "完整路径");
                egui::Frame::new()
                    .fill(palette.bg_primary)
                    .stroke(egui::Stroke::new(1.0, palette.border))
                    .corner_radius(egui::CornerRadius::same(5))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(resource.path.display().to_string())
                                .font(crate::theme::mono_font(11.0, 400))
                                .color(palette.text_secondary),
                        );
                    });
            });
        });
}

fn property_label(ui: &mut Ui, text: &str) {
    let palette = crate::theme::palette(ui.ctx());
    ui.add_space(10.0);
    ui.label(
        RichText::new(text)
            .font(crate::theme::sans_font(10.0, 600))
            .color(palette.text_secondary),
    );
}

fn render_statusbar(
    ui: &mut Ui,
    panel_state: &ResourcePanelState,
    resources: &[DbcResource],
    can_edit: bool,
    error: Option<&str>,
) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, palette.border),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(14.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |status| {
            if let Some(error) = error {
                status.colored_label(palette.error, error);
            } else if resources.is_empty() {
                status.label(
                    RichText::new("未加载数据库文件")
                        .font(crate::theme::sans_font(11.0, 400))
                        .color(palette.text_secondary),
                );
            } else {
                status.label(
                    RichText::new(format!(
                        "{} 个文件{}",
                        resources.len(),
                        if panel_state.selected_resources.is_empty() {
                            String::new()
                        } else {
                            format!(" · 已选中 {} 个", panel_state.selected_resources.len())
                        }
                    ))
                    .font(crate::theme::sans_font(11.0, 400))
                    .color(palette.text_secondary),
                );
            }
            if !can_edit {
                status.with_layout(Layout::right_to_left(Align::Center), |status| {
                    status.label(
                        RichText::new("停止回放后才能修改数据库资源")
                            .font(crate::theme::sans_font(10.0, 400))
                            .color(palette.warning),
                    );
                });
            }
        },
    );
}

fn column_rects(rect: egui::Rect) -> (egui::Rect, egui::Rect, egui::Rect) {
    let name_width = (rect.width() * 0.55)
        .max(170.0)
        .min((rect.width() - 150.0).max(0.0));
    let type_width = 76.0_f32.min((rect.width() - name_width).max(0.0));
    let name_rect = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.left() + name_width, rect.bottom()),
    );
    let type_rect = egui::Rect::from_min_max(
        egui::pos2(name_rect.right(), rect.top()),
        egui::pos2(name_rect.right() + type_width, rect.bottom()),
    );
    let channel_rect =
        egui::Rect::from_min_max(egui::pos2(type_rect.right(), rect.top()), rect.max);
    (name_rect, type_rect, channel_rect)
}

fn paint_column_dividers(ui: &Ui, rect: egui::Rect, name_right: f32, type_right: f32) {
    let palette = crate::theme::palette(ui.ctx());
    for x in [name_right, type_right] {
        ui.painter().line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.0, palette.border.gamma_multiply(0.3)),
        );
    }
}

fn select_resource(
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    path: &PathBuf,
    modifiers: egui::Modifiers,
) {
    if modifiers.shift {
        if let Some(anchor) = panel_state.last_selected_resource.as_ref() {
            let start = resources
                .iter()
                .position(|resource| &resource.path == anchor);
            let end = resources.iter().position(|resource| &resource.path == path);
            if let (Some(start), Some(end)) = (start, end) {
                let (start, end) = if start <= end {
                    (start, end)
                } else {
                    (end, start)
                };
                panel_state.selected_resources = resources[start..=end]
                    .iter()
                    .map(|resource| resource.path.clone())
                    .collect();
            }
        } else {
            panel_state.selected_resources = [path.clone()].into();
        }
    } else if modifiers.command || modifiers.ctrl {
        if !panel_state.selected_resources.remove(path) {
            panel_state.selected_resources.insert(path.clone());
        }
    } else {
        panel_state.selected_resources = [path.clone()].into();
    }
    panel_state.last_selected_resource = Some(path.clone());
    if panel_state.selected_resources.len() != 1 {
        panel_state.database_properties_open = false;
    }
}

fn resource_type(path: &std::path::Path) -> &'static str {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ldf"))
    {
        "LDF"
    } else {
        "DBC"
    }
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
