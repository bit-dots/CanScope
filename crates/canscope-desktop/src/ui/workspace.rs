use crate::data::client::ChartDataClient;
use crate::data::session_runtime::SessionRuntime;
use crate::ui::chart_sidebar::SidebarState;
use crate::ui::frame_table::FrameTableState;
use crate::ui::playback::PlaybackPanelState;
use crate::ui::resource::ResourcePanelState;
use canscope_app_core::{AppState, ChartSignalRef, Event};
use egui::Ui;
use wgpu::TextureFormat;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    detached_frame_monitor: &mut Option<canscope_app_core::PanelId>,
    chart_client: &mut ChartDataClient,
    session: &SessionRuntime,
    frame_table_state: &mut FrameTableState,
    playback_panel_state: &mut PlaybackPanelState,
    resource_panel_state: &mut ResourcePanelState,
    sidebar_state: &mut SidebarState,
    signals: &[ChartSignalRef],
    available_signal_groups: &[canscope_app_core::DbcSignalGroup],
    available_dbc_network_messages: &[canscope_app_core::DbcNetworkMessage],
    dbc_error: Option<&str>,
    latest: f64,
    target_format: TextureFormat,
) -> Vec<Event> {
    crate::workspace::render(
        root,
        state,
        detached_frame_monitor,
        chart_client,
        session,
        frame_table_state,
        playback_panel_state,
        resource_panel_state,
        sidebar_state,
        signals,
        available_signal_groups,
        available_dbc_network_messages,
        dbc_error,
        latest,
        target_format,
    )
}
