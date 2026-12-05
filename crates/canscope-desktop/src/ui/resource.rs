use std::path::PathBuf;

use crate::theme::{ERROR, WARNING};
use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcConflictPolicy, DbcResource, Event,
    PlaybackStatus,
};
use egui::{Context, Ui};
use egui_lucide::Lucide;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ResourceTab {
    #[default]
    Dbcs,
    Channels,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ExplorerTab {
    #[default]
    Project,
    Network,
}

#[derive(Default)]
pub struct ResourcePanelState {
    explorer_tab: ExplorerTab,
    explorer_search: String,
    channels: Vec<ChannelBinding>,
    selected_channel: Option<u8>,
    conflict: DbcConflictPolicy,
    channel_search: String,
    database_search: String,
    dirty: bool,
    channel_dialog_open: bool,
    database_dialog_open: bool,
    selected_resources: std::collections::BTreeSet<PathBuf>,
    confirm_remove: Option<Vec<PathBuf>>,
}

impl ResourcePanelState {
    pub fn open_channel_config(&mut self) {
        self.channel_dialog_open = true;
    }

    pub fn open_database_manager(&mut self) {
        self.database_dialog_open = true;
    }

    pub fn discard_draft(&mut self, bindings: &[ChannelBinding], conflict: DbcConflictPolicy) {
        self.channels = bindings.to_vec();
        self.conflict = conflict;
        self.selected_channel = self.channels.first().map(|channel| channel.bus_id);
        self.dirty = false;
    }
}

pub fn render(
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

fn render_management_content(
    ui: &mut Ui,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    signal_groups: &[canscope_app_core::DbcSignalGroup],
    error: Option<&str>,
    tab: ResourceTab,
    close_dialog: &mut bool,
) -> Vec<Event> {
    let mut events = Vec::new();
    let can_edit = state.session.playback.state == PlaybackStatus::Stopped;
    if !panel_state.dirty {
        panel_state.channels = bindings.to_vec();
        panel_state.conflict = conflict;
    }
    if panel_state.selected_channel.is_none_or(|selected| {
        !panel_state
            .channels
            .iter()
            .any(|item| item.bus_id == selected)
    }) {
        panel_state.selected_channel = panel_state.channels.first().map(|channel| channel.bus_id);
    }

    let mut search = match tab {
        ResourceTab::Dbcs => panel_state.database_search.clone(),
        ResourceTab::Channels => panel_state.channel_search.clone(),
    };
    ui.horizontal(|ui| {
        ui.label("搜索");
        ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("DBC、CAN、ID、信号名或单位")
                .desired_width(240.0),
        );
    });
    if let Some(error) = error {
        ui.colored_label(ERROR, error);
        ui.separator();
    }
    if !can_edit {
        ui.colored_label(WARNING, "停止回放后才能修改 DBC 资源或通道配置。");
    }

    match tab {
        ResourceTab::Dbcs => {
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
                            let mut selected =
                                panel_state.selected_resources.contains(&resource.path);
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
        }
        ResourceTab::Channels => {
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
                                            egui::Button::image(
                                                Lucide::ArrowDown.size(16.0).image(),
                                            )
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
        }
    }
    match tab {
        ResourceTab::Dbcs => panel_state.database_search = search,
        ResourceTab::Channels => panel_state.channel_search = search,
    }
    events
}

pub fn render_dialogs(
    ctx: &Context,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    signal_groups: &[canscope_app_core::DbcSignalGroup],
    error: Option<&str>,
) -> Vec<Event> {
    let mut events = Vec::new();
    if panel_state.channel_dialog_open {
        let mut open = true;
        let mut close_dialog = false;
        egui::Window::new("通道配置")
            .open(&mut open)
            .default_size([840.0, 560.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                events.extend(render_management_content(
                    ui,
                    state,
                    panel_state,
                    resources,
                    bindings,
                    conflict,
                    signal_groups,
                    error,
                    ResourceTab::Channels,
                    &mut close_dialog,
                ));
            });
        panel_state.channel_dialog_open = open && !close_dialog;
        if !panel_state.channel_dialog_open && panel_state.dirty {
            panel_state.discard_draft(bindings, conflict);
        }
    }
    if panel_state.database_dialog_open {
        let mut open = true;
        let mut close_dialog = false;
        egui::Window::new("数据库管理")
            .open(&mut open)
            .default_size([720.0, 520.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                events.extend(render_management_content(
                    ui,
                    state,
                    panel_state,
                    resources,
                    bindings,
                    conflict,
                    signal_groups,
                    error,
                    ResourceTab::Dbcs,
                    &mut close_dialog,
                ));
            });
        panel_state.database_dialog_open = open && !close_dialog;
        if !panel_state.database_dialog_open {
            panel_state.selected_resources.clear();
            panel_state.confirm_remove = None;
        }
    }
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

fn resource_matches_search(
    resource: &DbcResource,
    search: &str,
    channels: &[ChannelBinding],
    signal_groups: &[canscope_app_core::DbcSignalGroup],
) -> bool {
    let query = search.trim().to_lowercase();
    query.is_empty()
        || resource.name.to_lowercase().contains(&query)
        || resource
            .path
            .to_string_lossy()
            .to_lowercase()
            .contains(&query)
        || channels.iter().any(|channel| {
            channel.dbc_paths.contains(&resource.path)
                && format!("can {}", channel.bus_id + 1).contains(&query)
        })
        || signal_groups.iter().any(|group| {
            group.dbc_name == resource.name && signal_group_matches_search(group, &query)
        })
}

fn signal_group_matches_search(group: &canscope_app_core::DbcSignalGroup, search: &str) -> bool {
    let query = search.trim().to_lowercase();
    query.is_empty()
        || group.dbc_name.to_lowercase().contains(&query)
        || group.message_name.to_lowercase().contains(&query)
        || group.sender.to_lowercase().contains(&query)
        || format!("can {}", group.bus_id + 1).contains(&query)
        || format!("0x{:X}", group.can_id)
            .to_lowercase()
            .contains(&query)
        || group.signals.iter().any(|signal| {
            signal.name.to_lowercase().contains(&query)
                || signal.unit.to_lowercase().contains(&query)
        })
}

fn select_can_id_filter(state: &mut AppState, can_id: u32) -> Event {
    let mut filter = state.session.filter.clone();
    filter.can_id = format!("0x{can_id:X}");
    state.apply(Command::SetFrameFilter(filter))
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
    use canscope_app_core::FrameFilter;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn discarding_channel_draft_restores_bindings_without_clearing_database_selection() {
        let current = vec![ChannelBinding::new(2)];
        let mut panel_state = ResourcePanelState {
            channels: vec![ChannelBinding::new(7)],
            dirty: true,
            selected_resources: std::collections::BTreeSet::from([PathBuf::from("engine.dbc")]),
            confirm_remove: Some(vec![PathBuf::from("engine.dbc")]),
            ..ResourcePanelState::default()
        };

        panel_state.discard_draft(&current, DbcConflictPolicy::FirstWins);

        assert_eq!(panel_state.channels, current);
        assert_eq!(panel_state.selected_channel, Some(2));
        assert_eq!(panel_state.conflict, DbcConflictPolicy::FirstWins);
        assert!(!panel_state.dirty);
        assert_eq!(
            panel_state.selected_resources,
            std::collections::BTreeSet::from([PathBuf::from("engine.dbc")])
        );
        assert_eq!(
            panel_state.confirm_remove,
            Some(vec![PathBuf::from("engine.dbc")])
        );
    }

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

    #[test]
    fn network_signal_selection_sets_global_can_id_filter() {
        let mut state = AppState::default();
        let mut filter = FrameFilter::default();
        filter.name = "Engine".into();
        state.apply(Command::SetFrameFilter(filter));

        let event = select_can_id_filter(&mut state, 0x1abc);

        assert_eq!(state.session.filter.can_id, "0x1ABC");
        assert_eq!(state.session.filter.name, "Engine");
        assert_eq!(
            event,
            Event::FrameFilterChanged(state.session.filter.clone())
        );
    }

    #[test]
    fn network_search_matches_channel_id_signal_and_unit() {
        let group = canscope_app_core::DbcSignalGroup {
            bus_id: 2,
            dbc_name: "engine.dbc".into(),
            message_name: "EngineStatus".into(),
            sender: "ECU".into(),
            can_id: 0x123,
            is_extended: false,
            signals: vec![canscope_app_core::ChartSignalRef {
                key: canscope_chartdata::SeriesKey {
                    bus_id: 2,
                    can_id: 0x123,
                    is_extended: false,
                    signal_name: "Speed".into(),
                },
                name: "Speed".into(),
                unit: "km/h".into(),
                color: [72, 160, 220, 255],
            }],
        };

        assert!(signal_group_matches_search(&group, "can 3"));
        assert!(signal_group_matches_search(&group, "0x123"));
        assert!(signal_group_matches_search(&group, "km/h"));
        assert!(!signal_group_matches_search(&group, "unknown"));
    }

    #[test]
    fn resource_search_matches_bound_channel_and_signal_metadata() {
        let path = PathBuf::from("engine.dbc");
        let resource = DbcResource {
            path: path.clone(),
            name: "engine.dbc".into(),
            loaded: true,
            error: None,
        };
        let mut channel = ChannelBinding::new(2);
        channel.dbc_paths.push(path);
        let group = canscope_app_core::DbcSignalGroup {
            bus_id: 2,
            dbc_name: "engine.dbc".into(),
            message_name: "EngineStatus".into(),
            sender: "ECU".into(),
            can_id: 0x123,
            is_extended: false,
            signals: vec![canscope_app_core::ChartSignalRef {
                key: canscope_chartdata::SeriesKey {
                    bus_id: 2,
                    can_id: 0x123,
                    is_extended: false,
                    signal_name: "Speed".into(),
                },
                name: "Speed".into(),
                unit: "km/h".into(),
                color: [72, 160, 220, 255],
            }],
        };

        assert!(resource_matches_search(
            &resource,
            "CAN 3",
            &[channel],
            std::slice::from_ref(&group)
        ));
        assert!(resource_matches_search(
            &resource,
            "speed",
            &[],
            std::slice::from_ref(&group)
        ));
    }

    #[test]
    fn project_ribbon_shortcuts_open_independent_dialogs() {
        for (button, expected_tab) in [
            ("通道", ResourceTab::Channels),
            ("数据库", ResourceTab::Dbcs),
        ] {
            let mut app_state = AppState::default();
            let mut ribbon_state = crate::ui::ribbon::RibbonState::default();
            let mut panel_state = ResourcePanelState::default();
            let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
                crate::ui::ribbon::render_with_state(
                    ui,
                    &mut app_state,
                    &mut ribbon_state,
                    &mut panel_state,
                    true,
                );
            });

            harness.get_by_label("项目").click();
            harness.run();
            harness.get_by_label(button).click();
            harness.run();
            drop(harness);

            assert!(app_state.panels.is_empty());
            assert_eq!(
                panel_state.channel_dialog_open,
                expected_tab == ResourceTab::Channels
            );
            assert_eq!(
                panel_state.database_dialog_open,
                expected_tab == ResourceTab::Dbcs
            );
        }
    }

    #[test]
    fn project_configuration_shortcuts_are_disabled_during_playback() {
        let mut app_state = AppState::default();
        app_state.session.playback.state = PlaybackStatus::Playing;
        let mut ribbon_state = crate::ui::ribbon::RibbonState::default();
        let mut panel_state = ResourcePanelState::default();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            crate::ui::ribbon::render_with_state(
                ui,
                &mut app_state,
                &mut ribbon_state,
                &mut panel_state,
                true,
            );
        });

        harness.get_by_label("项目").click();
        harness.run();
        harness.get_by_label("通道").click();
        harness.run();
        drop(harness);

        assert!(app_state.panels.is_empty());
        assert!(!panel_state.channel_dialog_open);
        assert!(!panel_state.database_dialog_open);
    }
}
