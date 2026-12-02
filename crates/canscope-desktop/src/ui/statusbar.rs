use egui::Ui;

use crate::data::client::ChartDataClient;
use crate::data::synthetic::SyntheticRuntime;
use crate::theme::SUCCESS;

pub fn render(root: &mut Ui, synthetic: &SyntheticRuntime, client: &ChartDataClient) {
    let latest = synthetic.latest_timestamp();
    let info = client.session_info();
    egui::Panel::bottom("statusbar")
        .exact_size(28.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(SUCCESS, "准备就绪");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "缓存 {} KB",
                        (info.raw_bytes + info.lod_bytes) / 1024
                    ));
                    ui.separator();
                    ui.label(format!("数据点 {}", info.total_samples));
                    ui.separator();
                    ui.label(format!("{latest:.1}s"));
                });
            });
        });
}
