use crate::data::client::ChartDataClient;
use crate::data::session_runtime::SessionRuntime;
use crate::ui::frame_table::FrameTableState;
use crate::ui::playback::PlaybackPanelState;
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
        latest,
        target_format,
    )
}
