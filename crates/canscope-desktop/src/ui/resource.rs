use std::path::PathBuf;

use crate::theme::{ERROR, WARNING};
use canscope_app_core::{
    AppState, ChannelBinding, Command, DbcCommand, DbcConflictPolicy, DbcResource, Event,
    PlaybackStatus,
};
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
    database_search: String,
    expanded_nodes: std::collections::BTreeSet<String>,
    dirty: bool,
    channel_dialog_open: bool,
    database_dialog_open: bool,
    selected_resources: std::collections::BTreeSet<PathBuf>,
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
            database_search: String::new(),
            expanded_nodes: std::collections::BTreeSet::from([
                "project:databases".to_string(),
                "project:workspace".to_string(),
                "network:root".to_string(),
            ]),
            dirty: false,
            channel_dialog_open: false,
            database_dialog_open: false,
            selected_resources: std::collections::BTreeSet::new(),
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
    signal_groups: &[canscope_app_core::DbcSignalGroup],
    error: Option<&str>,
) -> Vec<Event> {
    let mut events = Vec::new();
    if panel_state.channel_dialog_open {
        let mut close_dialog = false;
        let settings_was_open = panel_state.channel_settings_open;
        let modal_response =
            egui::Modal::new(egui::Id::unique(egui::IdSalt::new("channel-config-modal")))
                .backdrop_color(crate::theme::OVERLAY_BG)
                .frame(
                    egui::Frame::new()
                        .fill(crate::theme::BG_SECONDARY)
                        .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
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
        let mut open = true;
        egui::Window::new("数据库管理")
            .open(&mut open)
            .default_size([720.0, 520.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                events.extend(database_manager::render(
                    ui,
                    state,
                    panel_state,
                    resources,
                    bindings,
                    conflict,
                    signal_groups,
                    error,
                ));
            });
        panel_state.database_dialog_open = open;
        if !panel_state.database_dialog_open {
            panel_state.selected_resources.clear();
            panel_state.confirm_remove = None;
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
    if let Some(error) = error {
        ui.colored_label(ERROR, error);
        ui.separator();
    }
    if state.session.playback.state != PlaybackStatus::Stopped {
        ui.colored_label(WARNING, "停止回放后才能修改 DBC 资源或通道配置。");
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
                    &[],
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
        let _ = harness.get_by_label("确定");
        let _ = harness.get_by_label("应用");
        let _ = harness.get_by_label("取消");
    }
}
