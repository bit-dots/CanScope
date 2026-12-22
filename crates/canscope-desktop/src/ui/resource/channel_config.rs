use super::*;
use egui::{Align, Layout, RichText, Ui, Vec2};
use egui_lucide::Lucide;
use std::path::{Path, PathBuf};

pub(super) fn render(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    error: Option<&str>,
    close_dialog: &mut bool,
) -> Vec<Event> {
    let palette = crate::theme::palette(ui.ctx());
    let mut events = Vec::new();
    sync_channel_draft(panel_state, bindings, conflict);
    let can_edit = state.session.playback.state == PlaybackStatus::Stopped;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(crate::ui::components::icon(ui, Lucide::Network, 16.0));
                ui.label(
                    RichText::new("通道管理")
                        .font(crate::theme::sans_font(14.0, 600))
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::ui::components::icon_button(ui, Lucide::X, 15.0, "关闭", true)
                        .clicked()
                    {
                        *close_dialog = true;
                    }
                });
            });
            ui.separator();
            render_edit_status(ui, state, error);

            let (toolbar_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(toolbar_rect, 0.0, palette.bg_secondary);
            ui.painter().line_segment(
                [toolbar_rect.left_bottom(), toolbar_rect.right_bottom()],
                egui::Stroke::new(1.0, palette.border),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(toolbar_rect.shrink2(Vec2::new(12.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
                |toolbar| {
                    if toolbar
                        .add_enabled_ui(can_edit && panel_state.channels.len() < 16, |toolbar| {
                            crate::ui::components::icon_button_ghost_with_color(
                                toolbar,
                                Lucide::Plus,
                                16.0,
                                palette.text_secondary,
                                "新增通道",
                                palette.bg_tertiary,
                                egui::Stroke::new(1.0, palette.border),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        add_channel(panel_state);
                    }
                    toolbar.with_layout(Layout::right_to_left(Align::Center), |toolbar| {
                        if toolbar
                            .add_enabled_ui(can_edit, |toolbar| {
                                crate::ui::components::icon_button_ghost_with_color(
                                    toolbar,
                                    Lucide::Settings,
                                    16.0,
                                    palette.text_secondary,
                                    "通道配置设置",
                                    palette.bg_tertiary,
                                    egui::Stroke::new(1.0, palette.border),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            panel_state.channel_settings_draft = panel_state.conflict;
                            panel_state.channel_settings_open = true;
                        }
                    });
                },
            );

            let main_height = (ui.available_height() - 44.0).max(80.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(210.0, main_height),
                    Layout::top_down(Align::Min),
                    |sidebar| render_channel_list(sidebar, panel_state, can_edit),
                );
                ui.separator();
                let detail_width = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(detail_width, main_height),
                    Layout::top_down(Align::Min),
                    |detail| {
                        egui::ScrollArea::vertical()
                            .id_salt("channel-config-detail")
                            .auto_shrink([false, false])
                            .show(detail, |detail| {
                                render_channel_detail(detail, panel_state, resources, can_edit)
                            });
                    },
                );
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let confirm = ui
                        .add_enabled_ui(can_edit, |ui| {
                            crate::ui::components::button(
                                ui,
                                "确定",
                                crate::ui::components::ButtonVariant::Accent,
                            )
                        })
                        .inner;
                    if confirm.clicked() {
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

                    let apply = ui
                        .add_enabled_ui(can_edit && panel_state.dirty, |ui| {
                            crate::ui::components::button(
                                ui,
                                "应用",
                                crate::ui::components::ButtonVariant::Default,
                            )
                        })
                        .inner;
                    if apply.clicked() {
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

                    if crate::ui::components::button(
                        ui,
                        "取消",
                        crate::ui::components::ButtonVariant::Default,
                    )
                    .clicked()
                    {
                        panel_state.discard_draft(bindings, conflict);
                        *close_dialog = true;
                    }
                });
            });
        });
    events
}

fn render_channel_list(ui: &mut Ui, panel_state: &mut ResourcePanelState, can_edit: bool) {
    let palette = crate::theme::palette(ui.ctx());
    let mut remove_bus = None;
    egui::ScrollArea::vertical()
        .id_salt("channel-config-channel-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if panel_state.channels.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.add(crate::ui::components::icon(ui, Lucide::Radio, 20.0));
                        ui.label("尚未添加通道");
                        ui.label(
                            RichText::new("使用上方 + 按钮添加")
                                .font(crate::theme::sans_font(11.0, 400))
                                .color(palette.text_muted),
                        );
                    });
                });
                return;
            }

            for channel in &mut panel_state.channels {
                let selected = panel_state.selected_channel == Some(channel.bus_id);
                let bus_id = channel.bus_id;
                let (row_rect, row_response) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 34.0),
                    egui::Sense::click(),
                );
                row_response
                    .clone()
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if row_response.clicked() {
                    panel_state.selected_channel = Some(bus_id);
                    panel_state.resource_picker_open = false;
                    panel_state.channel_error = None;
                }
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
                    .rect_filled(row_rect, egui::CornerRadius::same(4), fill);
                if selected {
                    ui.painter().rect_stroke(
                        row_rect,
                        egui::CornerRadius::same(4),
                        egui::Stroke::new(1.0, palette.accent.gamma_multiply(0.35)),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(row_rect.shrink2(Vec2::new(7.0, 0.0)))
                        .layout(Layout::left_to_right(Align::Center)),
                    |row| {
                        row.spacing_mut().item_spacing.x = 6.0;
                        let mut enabled = channel.enabled;
                        if row
                            .add_enabled(can_edit, egui::Checkbox::new(&mut enabled, ""))
                            .on_hover_text(if enabled {
                                "参与 DBC 解析"
                            } else {
                                "不参与 DBC 解析"
                            })
                            .changed()
                        {
                            channel.enabled = enabled;
                            panel_state.dirty = true;
                        }
                        let channel_label = format!("CAN {}", channel.bus_id + 1);
                        let select_response = row
                            .add(
                                egui::Label::new(
                                    RichText::new(&channel_label)
                                        .font(crate::theme::sans_font(13.0, 500))
                                        .color(if selected {
                                            palette.text_primary
                                        } else {
                                            palette.text_secondary
                                        }),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        select_response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                true,
                                channel_label.clone(),
                            )
                        });
                        if select_response.clicked() {
                            panel_state.selected_channel = Some(bus_id);
                            panel_state.resource_picker_open = false;
                            panel_state.channel_error = None;
                        }
                        row.with_layout(Layout::right_to_left(Align::Center), |actions| {
                            if actions
                                .add_enabled_ui(can_edit, |actions| {
                                    crate::ui::components::icon_button_ghost_with_color(
                                        actions,
                                        Lucide::Trash,
                                        13.0,
                                        palette.text_muted,
                                        &format!("删除 CAN {}", bus_id + 1),
                                        palette.bg_tertiary,
                                        egui::Stroke::NONE,
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                remove_bus = Some(bus_id);
                            }
                        });
                    },
                );
            }
        });
    if let Some(bus_id) = remove_bus {
        remove_channel(panel_state, bus_id);
    }
}

fn render_channel_detail(
    ui: &mut Ui,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    can_edit: bool,
) {
    let palette = crate::theme::palette(ui.ctx());
    let Some(bus_id) = panel_state.selected_channel else {
        ui.centered_and_justified(|ui| {
            ui.label("选择或添加一个通道以查看配置。");
        });
        return;
    };
    let Some(channel_index) = panel_state
        .channels
        .iter()
        .position(|channel| channel.bus_id == bus_id)
    else {
        return;
    };
    let paths = panel_state.channels[channel_index].dbc_paths.clone();

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add(crate::ui::components::icon(ui, Lucide::Network, 15.0));
        ui.label(
            RichText::new("硬件映射")
                .font(crate::theme::sans_font(12.0, 500))
                .color(palette.text_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new("暂未支持")
                    .font(crate::theme::sans_font(10.0, 400))
                    .color(palette.text_muted),
            );
        });
    });
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        if crate::ui::components::icon_button_ghost_with_color(
            ui,
            if panel_state.database_expanded {
                Lucide::ChevronDown
            } else {
                Lucide::ChevronRight
            },
            14.0,
            palette.text_secondary,
            if panel_state.database_expanded {
                "折叠数据库节点"
            } else {
                "展开数据库节点"
            },
            palette.bg_tertiary,
            egui::Stroke::NONE,
        )
        .clicked()
        {
            panel_state.database_expanded = !panel_state.database_expanded;
            if !panel_state.database_expanded {
                panel_state.resource_picker_open = false;
            }
        }
        ui.add(crate::ui::components::icon(ui, Lucide::Database, 15.0));
        ui.label(
            RichText::new("数据库")
                .font(crate::theme::sans_font(12.0, 500))
                .color(palette.text_primary),
        );
        egui::Frame::new()
            .fill(palette.bg_tertiary)
            .corner_radius(egui::CornerRadius::same(3))
            .inner_margin(egui::Margin::symmetric(5, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(paths.len().to_string())
                        .font(crate::theme::mono_font(10.0, 400))
                        .color(palette.text_secondary),
                );
            });

        let help_button = crate::ui::components::icon_button_ghost_with_color(
            ui,
            Lucide::CircleQuestionMark,
            14.0,
            palette.text_muted,
            "数据库节点说明",
            palette.bg_tertiary,
            egui::Stroke::NONE,
        );
        help_button.clone().on_hover_text(
            "管理当前通道绑定的 DBC。点击添加按钮绑定文件；拖动手柄调整顺序，点击解绑图标移除。",
        );
        if help_button.clicked() {
            panel_state.database_help_open = !panel_state.database_help_open;
        } else if help_button.gained_focus() {
            panel_state.database_help_open = true;
        }
        egui::Popup::from_response(&help_button)
            .open_bool(&mut panel_state.database_help_open)
            .width(260.0)
            .show(|ui| {
                ui.label(
                    RichText::new(
                        "管理当前通道绑定的 DBC。点击添加按钮绑定文件；拖动手柄调整顺序，点击解绑图标移除。",
                    )
                    .font(crate::theme::sans_font(11.0, 400))
                    .color(palette.text_secondary),
                );
            });
    });

    if panel_state.database_expanded {
        let child_start = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.vertical(|ui| {
                if paths.is_empty() {
                    ui.label(
                        RichText::new("尚未绑定 DBC")
                            .font(crate::theme::sans_font(11.0, 400))
                            .color(palette.text_muted),
                    );
                }
                let mut reorder = None;
                let mut remove_index = None;
                for (index, path) in paths.iter().enumerate() {
                    let (_, dropped) = ui.dnd_drop_zone::<usize, _>(
                        egui::Frame::new()
                            .fill(palette.bg_secondary)
                            .inner_margin(egui::Margin::same(0)),
                        |row| {
                            row.set_min_width(row.available_width());
                            row.set_min_height(36.0);
                            row.horizontal_centered(|row| {
                                egui::Frame::new()
                                    .fill(palette.bg_tertiary)
                                    .corner_radius(egui::CornerRadius::same(3))
                                    .inner_margin(egui::Margin::symmetric(5, 3))
                                    .show(row, |row| {
                                        row.label(
                                            RichText::new(format!("{:02}", index + 1))
                                                .font(crate::theme::mono_font(10.0, 400))
                                                .color(palette.text_muted),
                                        );
                                    });
                                row.add(crate::ui::components::icon(
                                    row,
                                    Lucide::FileText,
                                    15.0,
                                ));
                                let filename = file_name(path);
                                row.add(
                                    egui::Label::new(
                                        RichText::new(&filename)
                                            .font(crate::theme::sans_font(12.0, 400))
                                            .color(palette.text_primary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(path.display().to_string());
                                row.with_layout(
                                    Layout::right_to_left(Align::Center),
                                    |actions| {
                                        if actions
                                            .add_enabled_ui(can_edit, |actions| {
                                                crate::ui::components::icon_button_ghost_with_color(
                                                    actions,
                                                    Lucide::Link2Off,
                                                    14.0,
                                                    palette.text_muted,
                                                    "解除绑定",
                                                    palette.bg_tertiary,
                                                    egui::Stroke::NONE,
                                                )
                                            })
                                            .inner
                                            .clicked()
                                        {
                                            remove_index = Some(index);
                                        }
                                        let handle_response = if can_edit {
                                            actions
                                                .dnd_drag_source(
                                                    actions.make_persistent_id((
                                                        "channel-dbc-order",
                                                        bus_id,
                                                        index,
                                                    )),
                                                    index,
                                                    |handle_ui| {
                                                        crate::ui::components::icon_button_ghost_with_color(
                                                            handle_ui,
                                                            Lucide::Grip,
                                                            14.0,
                                                            palette.text_muted,
                                                            "拖动调整顺序；聚焦后可用方向键调整",
                                                            palette.bg_tertiary,
                                                            egui::Stroke::NONE,
                                                        )
                                                    },
                                                )
                                                .inner
                                        } else {
                                            crate::ui::components::icon_button(
                                                actions,
                                                Lucide::Grip,
                                                14.0,
                                                "拖动调整顺序",
                                                false,
                                            )
                                        };
                                        let key_target = if handle_response.has_focus() {
                                            actions.input_mut(|input| {
                                                if input.consume_key(
                                                    egui::Modifiers::NONE,
                                                    egui::Key::ArrowUp,
                                                ) {
                                                    index.checked_sub(1)
                                                } else if input.consume_key(
                                                    egui::Modifiers::NONE,
                                                    egui::Key::ArrowDown,
                                                ) {
                                                    (index + 1 < paths.len()).then_some(index + 1)
                                                } else {
                                                    None
                                                }
                                            })
                                        } else {
                                            None
                                        };
                                        if let Some(target) = key_target {
                                            reorder = Some((index, target));
                                        }
                                    },
                                );
                            });
                        },
                    );
                    if let Some(source) = dropped {
                        reorder = Some((*source, index));
                    }
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let available: Vec<_> = available_resources(resources, &paths);
                        let add_button = crate::ui::components::icon_button(
                            ui,
                            Lucide::Link2,
                            14.0,
                            if available.is_empty() {
                                "暂无可绑定的 DBC"
                            } else {
                                "绑定 DBC"
                            },
                            can_edit && !available.is_empty(),
                        );
                        if add_button.clicked() {
                            panel_state.resource_picker_open =
                                !panel_state.resource_picker_open;
                        }
                        let mut picker_open = panel_state.resource_picker_open;
                        let mut attach_path = None;
                        egui::Popup::from_response(&add_button)
                            .open_bool(&mut picker_open)
                            .width(260.0)
                            .show(|picker| {
                                picker.label("选择已导入的 DBC");
                                picker.separator();
                                for resource in &available {
                                    if picker
                                        .button(file_name(&resource.path))
                                        .on_hover_text(resource.path.display().to_string())
                                        .clicked()
                                    {
                                        attach_path = Some(resource.path.clone());
                                    }
                                }
                            });
                        panel_state.resource_picker_open = picker_open;
                        if let Some(path) = attach_path {
                            if let Some(channel) = panel_state.channels.get_mut(channel_index) {
                                channel.dbc_paths.push(path);
                            }
                            panel_state.dirty = true;
                            panel_state.resource_picker_open = false;
                            panel_state.channel_error = None;
                        }
                    });
                });

                if let Some(index) = remove_index {
                    if let Some(channel) = panel_state.channels.get_mut(channel_index) {
                        channel.dbc_paths.remove(index);
                    }
                    panel_state.dirty = true;
                    panel_state.resource_picker_open = false;
                    panel_state.channel_error = None;
                }
                if let Some((source, target)) = reorder {
                    if let Some(channel) = panel_state.channels.get_mut(channel_index) {
                        reorder_paths(&mut channel.dbc_paths, source, target);
                    }
                    panel_state.dirty = true;
                }
            });
        });
        let child_end = ui.cursor().min;
        ui.painter().vline(
            child_start.x + 8.0,
            child_start.y..=child_end.y,
            egui::Stroke::new(1.0, palette.border),
        );
    }

    if let Some(error) = panel_state.channel_error.as_deref() {
        ui.add_space(8.0);
        ui.colored_label(palette.error, error);
    }
}

fn add_channel(panel_state: &mut ResourcePanelState) {
    if panel_state.channels.len() >= 16 {
        return;
    }
    if let Some(bus_id) = (0..16).find(|bus_id| {
        !panel_state
            .channels
            .iter()
            .any(|channel| channel.bus_id == *bus_id)
    }) {
        panel_state.channels.push(ChannelBinding::new(bus_id));
        panel_state.channels.sort_by_key(|channel| channel.bus_id);
        panel_state.selected_channel = Some(bus_id);
        panel_state.resource_picker_open = false;
        panel_state.channel_error = None;
        panel_state.dirty = true;
    }
}

fn remove_channel(panel_state: &mut ResourcePanelState, bus_id: u8) {
    if panel_state
        .channels
        .iter()
        .find(|channel| channel.bus_id == bus_id)
        .is_some_and(|channel| !channel.dbc_paths.is_empty())
    {
        panel_state.selected_channel = Some(bus_id);
        panel_state.channel_error =
            Some("该通道仍绑定 DBC，请先在右侧数据库区域解除绑定。".to_string());
        return;
    }

    panel_state
        .channels
        .retain(|channel| channel.bus_id != bus_id);
    if panel_state.selected_channel == Some(bus_id) {
        panel_state.selected_channel = panel_state.channels.first().map(|channel| channel.bus_id);
    }
    panel_state.resource_picker_open = false;
    panel_state.channel_error = None;
    panel_state.dirty = true;
}

fn available_resources<'a>(
    resources: &'a [DbcResource],
    bound_paths: &[PathBuf],
) -> Vec<&'a DbcResource> {
    let mut available: Vec<_> = resources
        .iter()
        .filter(|resource| {
            resource.loaded
                && resource
                    .path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("dbc"))
                && !bound_paths.contains(&resource.path)
        })
        .collect();
    available.sort_by_key(|resource| file_name(&resource.path).to_lowercase());
    available
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn reorder_paths(paths: &mut Vec<PathBuf>, source: usize, target: usize) {
    if source >= paths.len() || target >= paths.len() || source == target {
        return;
    }
    let moved = paths.remove(source);
    paths.insert(target.min(paths.len()), moved);
}

pub(super) fn render_settings(
    ctx: &egui::Context,
    state: &AppState,
    panel_state: &mut ResourcePanelState,
) {
    let palette = crate::theme::palette(ctx);
    if !panel_state.channel_settings_open {
        return;
    }

    let mut close_dialog = false;
    let window_closed = crate::ui::components::settings_modal_window(
        ctx,
        egui::Id::unique("channel-config-settings-window"),
        "通道设置",
        |ui| {
            let can_edit = state.session.playback.state == PlaybackStatus::Stopped;
            let content_top = ui.max_rect().top();
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let body_height = (ui.available_height()
                - crate::ui::components::SETTINGS_MODAL_FOOTER_HEIGHT)
                .max(0.0);
            let body_row = ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(crate::ui::components::SETTINGS_MODAL_NAV_WIDTH, body_height),
                Layout::top_down(Align::Min),
                |nav| {
                    nav.set_min_width(crate::ui::components::SETTINGS_MODAL_NAV_WIDTH);
                    nav.set_max_width(crate::ui::components::SETTINGS_MODAL_NAV_WIDTH);
                    nav.set_min_height(body_height);
                    nav.set_max_height(body_height);
                    nav.painter()
                        .rect_filled(nav.max_rect(), 0.0, palette.bg_primary);
                    nav.spacing_mut().item_spacing.y = 3.0;
                    nav.add_space(16.0);
                    crate::ui::components::settings_modal_nav_item(
                        nav,
                        nav.scope_id().with("channel-conflict-policy"),
                        "冲突策略",
                        true,
                    );
                },
            );
            let (divider_rect, _) =
                ui.allocate_exact_size(Vec2::new(8.0, body_height), egui::Sense::hover());
            ui.add_space(26.0);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width().max(0.0), body_height),
                Layout::top_down(Align::Min),
                |content| {
                    content.add_space(22.0);
                    content.label(
                        RichText::new("重复 CAN ID 的处理方式")
                            .font(crate::theme::sans_font(15.0, 600))
                            .color(palette.text_primary),
                    );
                    content.add_space(18.0);
                    for (policy, label, description) in [
                        (
                            DbcConflictPolicy::LastWins,
                            "后绑定的 DBC 覆盖先绑定的",
                            "同一通道、CAN ID 和帧格式下，列表中靠后的 DBC 定义生效。",
                        ),
                        (
                            DbcConflictPolicy::FirstWins,
                            "先绑定的 DBC 优先",
                            "同一通道、CAN ID 和帧格式下，列表中靠前的 DBC 定义生效。",
                        ),
                    ] {
                        let selected = panel_state.channel_settings_draft == policy;
                        egui::Frame::new()
                            .fill(if selected {
                                palette.accent.gamma_multiply(0.10)
                            } else {
                                palette.bg_secondary
                            })
                            .stroke(egui::Stroke::new(1.0, palette.border))
                            .corner_radius(egui::CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(content, |option| {
                                option.add_enabled_ui(can_edit, |option| {
                                    option.radio_value(
                                        &mut panel_state.channel_settings_draft,
                                        policy,
                                        RichText::new(label)
                                            .font(crate::theme::sans_font(12.0, 600))
                                            .color(palette.text_primary),
                                    );
                                });
                                option.indent(label, |option| {
                                    option.label(
                                        RichText::new(description)
                                            .font(crate::theme::sans_font(11.0, 400))
                                            .color(palette.text_secondary),
                                    );
                                });
                            });
                        content.add_space(6.0);
                    }
                    content.add_space(10.0);
                    content.label(
                        RichText::new(
                            "设置作用于整个工程。标准帧与扩展帧分别处理，不会互相覆盖；DBC 顺序决定优先级。",
                        )
                        .font(crate::theme::sans_font(11.0, 400))
                        .color(palette.text_muted),
                    );
                },
            );
            divider_rect.center().x
        });
            let footer = crate::ui::components::settings_modal_footer_with_accessible_label(
                ui,
                "确定",
                None,
                can_edit,
                can_edit,
                body_row.inner,
                content_top,
            );
            if footer.reset_clicked {
                panel_state.channel_settings_draft = DbcConflictPolicy::LastWins;
            }
            if footer.confirm_clicked {
                if can_edit && panel_state.channel_settings_draft != panel_state.conflict {
                    panel_state.conflict = panel_state.channel_settings_draft;
                    panel_state.dirty = true;
                }
                close_dialog = true;
            }
            if footer.cancel_clicked {
                close_dialog = true;
            }
        },
    );
    panel_state.channel_settings_open = !(close_dialog || window_closed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn channel_settings_use_the_shared_window_layout() {
        let state = AppState::default();
        let mut panel_state = ResourcePanelState {
            channel_settings_open: true,
            ..ResourcePanelState::default()
        };
        let mut harness = Harness::builder()
            .with_size([1200.0, 900.0])
            .allow_missing_glyphs()
            .build_ui(|ui| render_settings(ui.ctx(), &state, &mut panel_state));

        harness.run();
        harness.get_by_label("冲突策略");
        harness.get_by_label("重复 CAN ID 的处理方式");
        harness.get_by_label("恢复默认");

        harness.get_by_label("先绑定的 DBC 优先").click();
        harness.run();
        harness.get_by_label("确定").click();
        harness.run();
        drop(harness);

        assert!(!panel_state.channel_settings_open);
        assert_eq!(
            panel_state.channel_settings_draft,
            DbcConflictPolicy::FirstWins
        );
        assert_eq!(panel_state.conflict, DbcConflictPolicy::FirstWins);
        assert!(panel_state.dirty);
    }

    #[test]
    fn adding_channel_uses_lowest_available_id_and_respects_channel_limit() {
        let mut panel_state = ResourcePanelState {
            channels: vec![ChannelBinding::new(0), ChannelBinding::new(2)],
            ..ResourcePanelState::default()
        };

        add_channel(&mut panel_state);

        assert_eq!(panel_state.selected_channel, Some(1));
        assert!(
            panel_state
                .channels
                .iter()
                .any(|channel| channel.bus_id == 1)
        );

        panel_state.channels = (0..16).map(ChannelBinding::new).collect();
        panel_state.dirty = false;
        add_channel(&mut panel_state);

        assert_eq!(panel_state.channels.len(), 16);
        assert!(!panel_state.dirty);
    }

    #[test]
    fn deleting_channel_requires_unbinding_its_databases_first() {
        let mut bound_channel = ChannelBinding::new(3);
        bound_channel.dbc_paths.push(PathBuf::from("engine.dbc"));
        let mut panel_state = ResourcePanelState {
            channels: vec![ChannelBinding::new(0), bound_channel],
            selected_channel: Some(0),
            ..ResourcePanelState::default()
        };

        remove_channel(&mut panel_state, 3);

        assert_eq!(panel_state.channels.len(), 2);
        assert_eq!(panel_state.selected_channel, Some(3));
        assert!(panel_state.channel_error.is_some());
        assert!(!panel_state.dirty);
    }

    #[test]
    fn dbc_picker_only_lists_loaded_and_unbound_dbc_resources() {
        let resources = vec![
            DbcResource {
                path: PathBuf::from("engine.dbc"),
                name: "engine.dbc".into(),
                loaded: true,
                error: None,
            },
            DbcResource {
                path: PathBuf::from("broken.dbc"),
                name: "broken.dbc".into(),
                loaded: false,
                error: Some("invalid DBC".into()),
            },
            DbcResource {
                path: PathBuf::from("notes.txt"),
                name: "notes.txt".into(),
                loaded: true,
                error: None,
            },
        ];

        assert_eq!(
            available_resources(&resources, &[PathBuf::from("engine.dbc")]),
            Vec::<&DbcResource>::new()
        );
        assert_eq!(
            available_resources(&resources, &[])
                .iter()
                .map(|resource| resource.name.as_str())
                .collect::<Vec<_>>(),
            vec!["engine.dbc"]
        );
    }

    #[test]
    fn dbc_binding_reorder_matches_target_row_drop_position() {
        let mut paths = vec![
            PathBuf::from("first.dbc"),
            PathBuf::from("second.dbc"),
            PathBuf::from("third.dbc"),
        ];

        reorder_paths(&mut paths, 0, 2);

        assert_eq!(
            paths,
            vec![
                PathBuf::from("second.dbc"),
                PathBuf::from("third.dbc"),
                PathBuf::from("first.dbc"),
            ]
        );
    }
}
