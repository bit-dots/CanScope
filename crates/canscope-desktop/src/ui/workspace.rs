use crate::data::client::ChartDataClient;
use crate::data::session_runtime::SessionRuntime;
use crate::ui::frame_table::FrameTableState;
use crate::ui::playback::PlaybackPanelState;
use crate::ui::resource::ResourcePanelState;
use canscope_app_core::{AppState, Event};
use egui::Ui;
use wgpu::TextureFormat;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    chart_client: &mut ChartDataClient,
    session: &SessionRuntime,
    frame_table_state: &mut FrameTableState,
    playback_panel_state: &mut PlaybackPanelState,
    resource_panel_state: &mut ResourcePanelState,
    available_signal_groups: &[canscope_app_core::DbcSignalGroup],
    dbc_error: Option<&str>,
    latest: f64,
    target_format: TextureFormat,
) -> Vec<Event> {
    crate::workspace::render(
        root,
        state,
        chart_client,
        session,
        frame_table_state,
        playback_panel_state,
        resource_panel_state,
        available_signal_groups,
        dbc_error,
        latest,
        target_format,
    )
}
