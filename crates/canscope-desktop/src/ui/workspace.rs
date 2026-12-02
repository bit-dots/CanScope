use crate::data::client::ChartDataClient;
use canscope_app_core::AppState;
use egui::Ui;
use wgpu::TextureFormat;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    chart_client: &mut ChartDataClient,
    latest: f64,
    target_format: TextureFormat,
) {
    crate::workspace::render(root, state, chart_client, latest, target_format);
}
