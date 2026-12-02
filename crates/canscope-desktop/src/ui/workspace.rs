use crate::data::client::ChartDataClient;
use canscope_app_core::AppState;
use egui::Ui;

pub fn render(root: &mut Ui, state: &mut AppState, chart_client: &mut ChartDataClient) {
    crate::workspace::render(root, state, chart_client);
}
