use std::collections::HashMap;
use std::path::PathBuf;

use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcConflictPolicy, DbcResource, Event,
    PlaybackStatus,
};
use canscope_dbc::DbcMessage;
use egui::{Context, Ui};
use egui_lucide::Lucide;

mod channel_config;
mod database_manager;
mod resource_manager;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ExplorerTab {
    #[default]
    Project,
    Network,
}

pub struct ResourcePanelState {
    explorer_tab: ExplorerTab,
    explorer_search: String,
    channels: Vec<ChannelBinding>,
    selected_channel: Option<u8>,
    conflict: DbcConflictPolicy,
    channel_settings_open: bool,
    channel_settings_draft: DbcConflictPolicy,
    channel_error: Option<String>,
    database_expanded: bool,
    database_help_open: bool,
    resource_picker_open: bool,
    database_expanded_paths: std::collections::BTreeSet<PathBuf>,
    database_expanded_sections: std::collections::BTreeSet<String>,
    database_expanded_messages: std::collections::BTreeSet<String>,
    database_expanded_nodes: std::collections::BTreeSet<String>,
    database_properties_open: bool,
    expanded_nodes: std::collections::BTreeSet<String>,
    dirty: bool,
    channel_dialog_open: bool,
    database_dialog_open: bool,
    selected_resources: std::collections::BTreeSet<PathBuf>,
    last_selected_resource: Option<PathBuf>,
    confirm_remove: Option<Vec<PathBuf>>,
}

impl Default for ResourcePanelState {
    fn default() -> Self {
        Self {
            explorer_tab: ExplorerTab::default(),
            explorer_search: String::new(),
            channels: Vec::new(),
            selected_channel: None,
            conflict: DbcConflictPolicy::default(),
            channel_settings_open: false,
            channel_settings_draft: DbcConflictPolicy::default(),
            channel_error: None,
            database_expanded: true,
            database_help_open: false,
            resource_picker_open: false,
            database_expanded_paths: std::collections::BTreeSet::new(),
            database_expanded_sections: std::collections::BTreeSet::new(),
            database_expanded_messages: std::collections::BTreeSet::new(),
            database_expanded_nodes: std::collections::BTreeSet::new(),
            database_properties_open: false,
            expanded_nodes: std::collections::BTreeSet::from([
                "project:databases".to_string(),
                "project:workspace".to_string(),
                "network:root".to_string(),
            ]),
            dirty: false,
            channel_dialog_open: false,
            database_dialog_open: false,
            selected_resources: std::collections::BTreeSet::new(),
            last_selected_resource: None,
            confirm_remove: None,
        }
    }
}

impl ResourcePanelState {
    pub fn open_channel_config(&mut self) {
        self.channel_dialog_open = true;
        self.selected_channel = None;
        self.channel_settings_open = false;
        self.database_expanded = true;
        self.database_help_open = false;
        self.resource_picker_open = false;
        self.channel_error = None;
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
    bindings: &[ChannelBinding],
    network_messages: &[canscope_app_core::DbcNetworkMessage],
) -> Vec<Event> {
    resource_manager::render(ui, state, panel_state, bindings, network_messages)
}

pub fn render_dialogs(
    ctx: &Context,
    state: &mut AppState,
    panel_state: &mut ResourcePanelState,
    resources: &[DbcResource],
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
    resource_messages: &HashMap<PathBuf, &[DbcMessage]>,
    resource_nodes: &HashMap<PathBuf, &[String]>,
    error: Option<&str>,
) -> Vec<Event> {
    let palette = crate::theme::palette(ctx);
    let mut events = Vec::new();
    if panel_state.channel_dialog_open {
        let mut close_dialog = false;
        let settings_was_open = panel_state.channel_settings_open;
        let modal_response =
            egui::Modal::new(egui::Id::unique(egui::IdSalt::new("channel-config-modal")))
                .backdrop_color(palette.overlay_bg)
                .frame(
                    egui::Frame::new()
                        .fill(palette.bg_secondary)
                        .stroke(egui::Stroke::new(1.0, palette.border))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(0)),
                )
                .show(ctx, |ui| {
                    let available = ctx.content_rect().size() - egui::vec2(32.0, 32.0);
                    let size = egui::vec2(780.0, 540.0).min(available);
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    events.extend(channel_config::render(
                        ui,
                        state,
                        panel_state,
                        resources,
                        bindings,
                        conflict,
                        error,
                        &mut close_dialog,
                    ));
                });
        if panel_state.channel_settings_open {
            channel_config::render_settings(ctx, state, panel_state);
        }
        let should_close = close_dialog || modal_response.should_close();
        panel_state.channel_dialog_open = !(should_close && !settings_was_open);
        if !panel_state.channel_dialog_open && panel_state.dirty {
            panel_state.discard_draft(bindings, conflict);
        }
        if !panel_state.channel_dialog_open {
            panel_state.channel_settings_open = false;
            panel_state.resource_picker_open = false;
            panel_state.database_help_open = false;
            panel_state.channel_error = None;
        }
    }
    if panel_state.database_dialog_open {
        let mut close_dialog = false;
        let modal_response = egui::Modal::new(egui::Id::unique(egui::IdSalt::new(
            "database-manager-modal",
        )))
        .backdrop_color(palette.overlay_bg)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ctx, |ui| {
            let available = ctx.content_rect().size() - egui::vec2(32.0, 32.0);
            let size = egui::vec2(800.0, 520.0).min(available);
            ui.set_min_size(size);
            ui.set_max_size(size);
            events.extend(database_manager::render(
                ui,
                state,
                panel_state,
                resources,
                bindings,
                conflict,
                resource_messages,
                resource_nodes,
                error,
                size,
                &mut close_dialog,
            ));
        });
        panel_state.database_dialog_open = !(close_dialog || modal_response.should_close());
        if !panel_state.database_dialog_open {
            panel_state.selected_resources.clear();
            panel_state.last_selected_resource = None;
            panel_state.confirm_remove = None;
            panel_state.database_properties_open = false;
        }
    }
    events
}

fn sync_channel_draft(
    panel_state: &mut ResourcePanelState,
    bindings: &[ChannelBinding],
    conflict: DbcConflictPolicy,
) {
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
}

fn render_edit_status(ui: &mut Ui, state: &AppState, error: Option<&str>) {
    let palette = crate::theme::palette(ui.ctx());
    if let Some(error) = error {
        ui.colored_label(palette.error, error);
        ui.separator();
    }
    if state.session.playback.state != PlaybackStatus::Stopped {
        ui.colored_label(palette.warning, "停止回放后才能修改 DBC 资源或通道配置。");
    }
}

fn network_message_matches_search(
    message: &canscope_app_core::DbcNetworkMessage,
    search: &str,
) -> bool {
    let query = search.trim().to_lowercase();
    query.is_empty()
        || message.name.to_lowercase().contains(&query)
        || message.sender.to_lowercase().contains(&query)
        || (message.sender.is_empty() && "unknown".contains(&query))
        || format!("can {}", message.bus_id + 1).contains(&query)
        || message.can_id.to_string().contains(&query)
        || format!("0x{:X}", message.can_id)
            .to_lowercase()
            .contains(&query)
}

fn network_signal_matches_search(
    signal: &canscope_app_core::DbcNetworkSignal,
    search: &str,
) -> bool {
    let query = search.trim().to_lowercase();
    query.is_empty()
        || signal.name.to_lowercase().contains(&query)
        || signal.unit.to_lowercase().contains(&query)
        || format!("{}:{}", signal.start_bit, signal.bit_length).contains(&query)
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

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::FrameFilter;
    use canscope_dbc::{ByteOrder, DbcMessage, DbcSignal, Multiplexer, SigValueType};
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn click_position(harness: &mut Harness, position: egui::Pos2) {
        harness.hover_at(position);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }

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
    fn project_ribbon_shortcuts_open_independent_dialogs() {
        for (button, channel_dialog, database_dialog) in
            [("通道", true, false), ("数据库", false, true)]
        {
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
            assert_eq!(panel_state.channel_dialog_open, channel_dialog);
            assert_eq!(panel_state.database_dialog_open, database_dialog);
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

    #[test]
    fn channel_config_modal_renders_legacy_channel_tree_and_actions() {
        let mut app_state = AppState::default();
        let mut panel_state = ResourcePanelState {
            channel_dialog_open: true,
            ..ResourcePanelState::default()
        };
        let mut channel = ChannelBinding::new(0);
        channel.dbc_paths.push(PathBuf::from("engine.dbc"));
        let resources = vec![DbcResource {
            path: PathBuf::from("engine.dbc"),
            name: "engine.dbc".into(),
            loaded: true,
            error: None,
        }];
        let bindings = vec![channel, ChannelBinding::new(1)];
        let harness = Harness::builder()
            .with_size([900.0, 700.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state,
                    &resources,
                    &bindings,
                    DbcConflictPolicy::LastWins,
                    &HashMap::new(),
                    &HashMap::new(),
                    None,
                );
            });

        let title_y = harness.get_by_label("通道管理").rect().center().y;
        let toolbar_y = harness.get_by_label("新增通道").rect().center().y;
        let settings_y = harness.get_by_label("通道配置设置").rect().center().y;
        assert!(
            toolbar_y - title_y < 60.0,
            "channel toolbar should remain directly below the title"
        );
        assert!(
            (toolbar_y - settings_y).abs() < 1.0,
            "toolbar actions should share a horizontal row"
        );
        let channel_one_y = harness.get_by_label("CAN 1").rect().center().y;
        let channel_two_y = harness.get_by_label("CAN 2").rect().center().y;
        assert!(
            channel_one_y - toolbar_y < 60.0,
            "channel rows should begin directly below the toolbar"
        );
        assert!(
            ((channel_two_y - channel_one_y) - 36.0).abs() < 2.0,
            "channel rows should keep the legacy 34px height and 2px gap: y1={channel_one_y}, y2={channel_two_y}"
        );
        let _ = harness.get_by_label("硬件映射");
        let _ = harness.get_by_label("数据库");
        let _ = harness.get_by_label("engine.dbc");
        let confirm = harness.get_by_label("确定").rect();
        let apply = harness.get_by_label("应用").rect();
        let cancel = harness.get_by_label("取消").rect();
        assert!(cancel.left() > harness.ctx.content_rect().center().x);
        assert!(cancel.right() < apply.left());
        assert!(apply.right() < confirm.left());
    }

    #[test]
    fn channel_config_modal_selects_channel_when_clicking_the_full_row() {
        let mut app_state = AppState::default();
        let panel_state = Rc::new(RefCell::new(ResourcePanelState {
            channel_dialog_open: true,
            channels: vec![ChannelBinding::new(0), ChannelBinding::new(1)],
            selected_channel: Some(0),
            ..ResourcePanelState::default()
        }));
        let bindings = vec![ChannelBinding::new(0), ChannelBinding::new(1)];
        let resources: Vec<DbcResource> = Vec::new();
        let panel_state_for_ui = Rc::clone(&panel_state);
        let mut harness = Harness::builder()
            .with_size([900.0, 700.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state_for_ui.borrow_mut(),
                    &resources,
                    &bindings,
                    DbcConflictPolicy::LastWins,
                    &HashMap::new(),
                    &HashMap::new(),
                    None,
                );
            });

        harness.get_by_label("CAN 2").click();
        harness.run();
        assert_eq!(panel_state.borrow().selected_channel, Some(1));

        let channel_one = harness.get_by_label("CAN 1").rect();
        click_position(
            &mut harness,
            egui::pos2(channel_one.right() + 80.0, channel_one.center().y),
        );
        assert_eq!(panel_state.borrow().selected_channel, Some(0));
    }

    #[test]
    fn database_manager_modal_renders_legacy_toolbar_and_resource_table() {
        let mut app_state = AppState::default();
        let mut panel_state = ResourcePanelState {
            database_dialog_open: true,
            ..ResourcePanelState::default()
        };
        let resources = vec![
            DbcResource {
                path: PathBuf::from("engine.dbc"),
                name: "engine.dbc".into(),
                loaded: true,
                error: None,
            },
            DbcResource {
                path: PathBuf::from("transmission.dbc"),
                name: "transmission.dbc".into(),
                loaded: true,
                error: None,
            },
        ];
        let mut channel = ChannelBinding::new(0);
        channel.dbc_paths.push(PathBuf::from("engine.dbc"));
        let bindings = vec![channel];
        let harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state,
                    &resources,
                    &bindings,
                    DbcConflictPolicy::LastWins,
                    &HashMap::new(),
                    &HashMap::new(),
                    None,
                );
            });

        let title_y = harness.get_by_label("数据库").rect().center().y;
        let add_y = harness.get_by_label("添加文件").rect().center().y;
        let engine_y = harness.get_by_label("engine.dbc").rect().center().y;
        let transmission_y = harness.get_by_label("transmission.dbc").rect().center().y;
        assert!(add_y > title_y);
        assert!(
            ((transmission_y - engine_y) - 30.0).abs() < 2.0,
            "database resource rows should match the legacy table density"
        );
        let _ = harness.get_by_label("移除选中文件");
        let _ = harness.get_by_label("属性");
        let _ = harness.get_by_label("清空全部");
        let _ = harness.get_by_label("文件名");
        let _ = harness.get_by_label("类型");
        let _ = harness.get_by_label("通道");
        let _ = harness.get_by_label("通道: engine.dbc");
    }

    #[test]
    fn database_manager_shows_raw_messages_without_channel_binding() {
        let mut app_state = AppState::default();
        let path = PathBuf::from("engine.dbc");
        let resources = vec![DbcResource {
            path: path.clone(),
            name: "engine.dbc".into(),
            loaded: true,
            error: None,
        }];
        let messages = vec![
            DbcMessage {
                can_id: 0x100,
                is_extended: false,
                name: "Engine".into(),
                dlc: 8,
                sender: "ECU".into(),
                signals: vec![DbcSignal {
                    name: "Speed".into(),
                    start_bit: 0,
                    bit_length: 8,
                    byte_order: ByteOrder::Intel,
                    value_type: SigValueType::Unsigned,
                    factor: 1.0,
                    offset: 0.0,
                    min: Some(0.0),
                    max: Some(255.0),
                    unit: "km/h".into(),
                    receivers: vec!["ECU".into()],
                    multiplexer: Multiplexer::None,
                    comment: None,
                    value_descriptions: Default::default(),
                    val_type: None,
                }],
                comment: None,
            },
            DbcMessage {
                can_id: 0x101,
                is_extended: false,
                name: "Heartbeat".into(),
                dlc: 1,
                sender: "ECU".into(),
                signals: Vec::new(),
                comment: None,
            },
        ];
        let resource_messages = HashMap::from([(path.clone(), messages.as_slice())]);
        let node_names = vec!["ECU".to_owned(), "CPM".to_owned()];
        let resource_nodes = HashMap::from([(path, node_names.as_slice())]);
        let mut panel_state = ResourcePanelState {
            database_dialog_open: true,
            ..ResourcePanelState::default()
        };
        let mut harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state,
                    &resources,
                    &[],
                    DbcConflictPolicy::LastWins,
                    &resource_messages,
                    &resource_nodes,
                    None,
                );
            });

        harness.get_by_label("展开 engine.dbc").click();
        harness.run();
        harness
            .get_by_role_and_label(egui::Role::Button, "Messages (2)")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(egui::Role::Button, "Engine")
            .click();
        harness.run();
        let _ = harness.get_by_role_and_label(egui::Role::Button, "Heartbeat");
        harness
            .get_by_role_and_label(egui::Role::Button, "Network nodes (2)")
            .click();
        harness.run();
        let ecu_name = harness
            .get_by_role_and_label(egui::Role::Label, "ECU")
            .rect();
        let cpm_name = harness
            .get_by_role_and_label(egui::Role::Label, "CPM")
            .rect();
        assert!(
            (ecu_name.left() - cpm_name.left()).abs() < 1.0,
            "nodes with and without messages should have aligned names: ECU={ecu_name:?}, CPM={cpm_name:?}"
        );
        harness
            .get_by_role_and_label(egui::Role::Button, "ECU")
            .click();
        harness.run();
        drop(harness);
        assert!(
            panel_state
                .database_expanded_messages
                .contains("engine.dbc:messages:256:false")
        );
        assert!(
            panel_state
                .database_expanded_nodes
                .contains("engine.dbc:node:ECU")
        );
    }

    #[test]
    fn database_manager_channel_binding_and_properties_follow_selection() {
        let mut app_state = AppState::default();
        let mut panel_state = ResourcePanelState {
            database_dialog_open: true,
            ..ResourcePanelState::default()
        };
        let path = PathBuf::from("engine.dbc");
        let resources = vec![DbcResource {
            path: path.clone(),
            name: "engine.dbc".into(),
            loaded: true,
            error: None,
        }];
        let bindings = vec![ChannelBinding::new(0)];
        let mut emitted_events = Vec::new();
        let mut harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                emitted_events.extend(render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state,
                    &resources,
                    &bindings,
                    DbcConflictPolicy::LastWins,
                    &HashMap::new(),
                    &HashMap::new(),
                    None,
                ));
            });

        harness.get_by_label("通道: engine.dbc").click();
        harness.run();
        harness.get_by_label("CAN 1").click();
        harness.run();
        harness.get_by_label("选择 engine.dbc").click();
        harness.run();
        harness.get_by_label("属性").click();
        harness.run();
        drop(harness);

        assert!(emitted_events.iter().any(|event| matches!(
            event,
            Event::DbcCommandRequested(DbcCommand::SetChannelBindings {
                bus_id: 0,
                paths,
                ..
            }) if paths == &vec![path.clone()]
        )));
        assert!(panel_state.selected_resources.contains(&path));
        assert!(panel_state.database_properties_open);
    }

    #[test]
    fn database_manager_empty_state_is_centered_above_the_bottom_statusbar() {
        let mut app_state = AppState::default();
        let mut panel_state = ResourcePanelState {
            database_dialog_open: true,
            ..ResourcePanelState::default()
        };
        let harness = Harness::builder()
            .with_size([1000.0, 800.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                render_dialogs(
                    ui.ctx(),
                    &mut app_state,
                    &mut panel_state,
                    &[],
                    &[],
                    DbcConflictPolicy::LastWins,
                    &HashMap::new(),
                    &HashMap::new(),
                    None,
                );
            });

        let toolbar_y = harness.get_by_label("添加文件").rect().center().y;
        let empty_lead = harness.get_by_label("暂无文件，点击").rect();
        let empty_tail = harness.get_by_label("添加").rect();
        let empty_y = empty_lead.center().y;
        let empty_center_x = (empty_lead.left() + empty_tail.right()) / 2.0;
        let status_y = harness.get_by_label("未加载数据库文件").rect().center().y;
        let expected_empty_y = (toolbar_y + status_y) / 2.0;
        assert!(
            status_y - toolbar_y > 400.0,
            "statusbar should stay at the bottom of the dialog: toolbar={toolbar_y}, status={status_y}"
        );
        assert!(
            (empty_center_x - 500.0).abs() < 30.0,
            "empty state should be centered horizontally in the dialog: center={empty_center_x}, lead={empty_lead:?}, tail={empty_tail:?}"
        );
        assert!(
            (empty_y - expected_empty_y).abs() < 30.0,
            "empty state should be centered between toolbar and statusbar: toolbar={toolbar_y}, empty={empty_y}, status={status_y}"
        );
    }
}
