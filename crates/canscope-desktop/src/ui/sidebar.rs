use canscope_app_core::AppState;
use egui::Ui;

pub fn render(root: &mut Ui, state: &mut AppState) {
    if !state.ui.sidebar_visible {
        return;
    }

    egui::Panel::left("sidebar")
        .exact_size(state.ui.sidebar_width)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("信号");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("0");
                });
            });
            ui.separator();
            ui.centered_and_justified(|ui| {
                ui.label("合成信号将在 N2c 接入");
            });
        });
}
