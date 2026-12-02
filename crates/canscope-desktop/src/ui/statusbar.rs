use egui::Ui;

pub fn render(root: &mut Ui) {
    egui::Panel::bottom("statusbar")
        .exact_size(28.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label("准备就绪");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("缓存 0 B");
                    ui.separator();
                    ui.label("数据点 0");
                });
            });
        });
}
