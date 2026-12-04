use egui::{CornerRadius, Response, Ui, WidgetText};
use egui_lucide::{Lucide, LucideIcon};

use crate::theme::{ACCENT, BG_SECONDARY, BG_TERTIARY, ERROR, FOCUS_RING, TEXT_PRIMARY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ButtonVariant {
    Muted,
    Default,
    Accent,
    Icon,
    Danger,
}

#[allow(dead_code)]
pub fn button(ui: &mut Ui, text: impl Into<WidgetText>, variant: ButtonVariant) -> Response {
    let mut button = egui::Button::new(text)
        .corner_radius(CornerRadius::same(4))
        .min_size(egui::vec2(0.0, 28.0));

    button = match variant {
        ButtonVariant::Muted => button
            .fill(BG_TERTIARY)
            .stroke(egui::Stroke::NONE)
            .sense(egui::Sense::click()),
        ButtonVariant::Default => button.fill(BG_TERTIARY).stroke(egui::Stroke::NONE),
        ButtonVariant::Accent => button.fill(ACCENT).stroke(egui::Stroke::NONE),
        ButtonVariant::Icon => button
            .fill(BG_SECONDARY)
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(28.0, 28.0)),
        ButtonVariant::Danger => button.fill(ERROR).stroke(egui::Stroke::NONE),
    };

    let response = ui.add(button);
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(4),
            egui::Stroke::new(2.0, FOCUS_RING),
            egui::StrokeKind::Inside,
        );
    }
    response
}

pub fn icon(icon: Lucide, size: f32) -> LucideIcon {
    icon.size(size).color(TEXT_PRIMARY).stroke_width(2.0)
}

#[allow(dead_code)]
pub fn icon_with_color(icon: Lucide, size: f32, color: egui::Color32) -> LucideIcon {
    icon.size(size).color(color).stroke_width(2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn button_variants_render_and_click() {
        let mut clicked = false;
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            if button(ui, "Accent", ButtonVariant::Accent).clicked() {
                clicked = true;
            }
            button(ui, "Muted", ButtonVariant::Muted);
            button(ui, "Danger", ButtonVariant::Danger);
        });

        harness.get_by_label("Accent").click();
        harness.run();
        drop(harness);
        assert!(clicked);
    }

    #[test]
    fn icon_helper_defaults_to_lucide_stroke_and_size() {
        let icon = icon(Lucide::X, 16.0);
        assert_eq!(icon.icon_id(), Lucide::X);
        assert!(icon.svg().contains("stroke-width=\"2\""));
    }
}
