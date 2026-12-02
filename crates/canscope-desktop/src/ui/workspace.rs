use egui::Ui;

pub fn render(root: &mut Ui) {
    egui::CentralPanel::default().show(root, |ui| {
        ui.centered_and_justified(|ui| {
            ui.label("工作区");
        });
    });
}
