use egui::{Align, Context, Layout, RichText, Vec2};

use crate::theme;
use crate::ui::components;

const DIALOG_SIZE: Vec2 = Vec2::new(520.0, 148.0);
const BRAND_ICON_SIZE: f32 = 22.0;
const BRAND_ICON_BYTES: &[u8] = include_bytes!("../../../../assets/icons/icon.png");

pub fn render(ctx: &Context, message: &str) {
    let palette = crate::theme::palette(ctx);
    let frame = egui::Frame::new()
        .fill(palette.bg_secondary)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(24, 18));

    egui::Modal::new(egui::Id::unique(egui::IdSalt::new("project-loading-modal")))
        .backdrop_color(palette.overlay_bg)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_size(DIALOG_SIZE);
            ui.set_max_size(DIALOG_SIZE);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::from_bytes(
                            "bytes://canscope-loading-brand.png",
                            BRAND_ICON_BYTES,
                        )
                        .fit_to_exact_size(Vec2::splat(BRAND_ICON_SIZE)),
                    );
                    ui.label(
                        RichText::new("CanScope")
                            .font(theme::sans_font(14.0, 600))
                            .color(palette.text_primary),
                    );
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                ui.label(
                    RichText::new("正在准备工程")
                        .font(theme::sans_font(19.0, 600))
                        .color(palette.text_primary),
                );
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add(
                        egui::Label::new(
                            RichText::new(message)
                                .font(theme::cjk_font(12.0, 400))
                                .color(palette.text_secondary),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(12.0);
                components::indeterminate_progress_bar(ui, 472.0);
            });
        });
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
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
            .build_ui(|ui| render(ui.ctx(), message));

        harness.get_by_label("CanScope");
        harness.get_by_label(message);
    }
}
