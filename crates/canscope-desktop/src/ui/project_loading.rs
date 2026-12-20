use egui::{Align, Layout, RichText, Ui, Vec2};

use crate::theme;

const BRAND_ICON_SIZE: f32 = 48.0;
const BRAND_ICON_BYTES: &[u8] = include_bytes!("../../../../assets/icons/icon.png");

pub fn render(root: &mut Ui, message: &str) {
    let palette = crate::theme::palette(root.ctx());
    egui_extras::install_image_loaders(root.ctx());
    let size = root.available_size_before_wrap();

    egui::Frame::NONE.fill(palette.bg_primary).show(root, |ui| {
        ui.set_min_size(size);
        ui.with_layout(
            Layout::top_down(Align::Center).with_main_align(Align::Center),
            |ui| {
                ui.add(
                    egui::Image::from_bytes("bytes://canscope-loading-brand.png", BRAND_ICON_BYTES)
                        .fit_to_exact_size(Vec2::splat(BRAND_ICON_SIZE)),
                );
                ui.add_space(24.0);
                ui.label(
                    RichText::new("正在准备工程")
                        .font(theme::sans_font(24.0, 600))
                        .color(palette.text_primary),
                );
                ui.add_space(18.0);
                egui::Frame::new()
                    .fill(palette.bg_secondary)
                    .stroke(egui::Stroke::new(1.0, palette.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add(
                                egui::Label::new(
                                    RichText::new(message)
                                        .font(theme::cjk_font(13.0, 400))
                                        .color(palette.text_secondary),
                                )
                                .wrap(),
                            );
                        });
                    });
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::render;

    #[test]
    fn project_loading_screen_shows_the_current_operation() {
        let message = "正在预扫描回放文件（1/2）：capture.asc，已索引 100 帧";
        let harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| render(ui, message));

        harness.get_by_label(message);
    }
}
