use egui::{RichText, Ui};

pub fn render(root: &mut Ui) {
    egui::Panel::top("ribbon")
        .exact_size(64.0)
        .show(root, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add(
                    egui::Button::new(RichText::new("连接").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
                ui.separator();
                ui.add(
                    egui::Button::new(RichText::new("测量").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
                ui.add(
                    egui::Button::new(RichText::new("曲线").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
                ui.separator();
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new("回放").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new("分析").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new("工具").size(13.0))
                        .min_size([96.0, 38.0].into()),
                );
            });
        });
}
