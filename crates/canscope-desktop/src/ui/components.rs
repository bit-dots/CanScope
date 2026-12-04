use egui::{CornerRadius, Response, Ui, WidgetText};
use egui_lucide::{Lucide, LucideIcon};

use crate::theme::{
    ACCENT, ACCENT_HOVER, BG_SECONDARY, BG_TERTIARY, ERROR, FOCUS_RING, TEXT_PRIMARY,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ButtonVariant {
    Muted,
    Default,
    Accent,
    Icon,
    Toggle,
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
        ButtonVariant::Toggle => button
            .fill(ACCENT)
            .stroke(egui::Stroke::new(1.0, ACCENT_HOVER))
            .sense(egui::Sense::click()),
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

pub fn render_gallery(ui: &mut Ui) {
    ui.heading("UI 组件 Gallery");
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        button(ui, "Muted", ButtonVariant::Muted);
        button(ui, "Default", ButtonVariant::Default);
        button(ui, "Accent", ButtonVariant::Accent);
        button(ui, "Toggle", ButtonVariant::Toggle);
        button(ui, "Icon", ButtonVariant::Icon);
        button(ui, "Danger", ButtonVariant::Danger);
        if ui.add(icon(Lucide::X, 16.0)).clicked() {}
    });

    ui.add_space(12.0);
    ui.label("状态色");
    ui.horizontal(|ui| {
        ui.colored_label(crate::theme::SUCCESS, "Success");
        ui.colored_label(crate::theme::WARNING, "Warning");
        ui.colored_label(crate::theme::ERROR, "Error");
    });

    ui.add_space(12.0);
    ui.label("文本与数据字体");
    ui.label(egui::RichText::new("IBM Plex Sans / 中文正文").text_style(egui::TextStyle::Body));
    ui.label(egui::RichText::new("7E8  12  FF").text_style(egui::TextStyle::Monospace));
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

    #[test]
    fn ui_sources_pass_symbol_compliance_scan() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        let mut offenders = Vec::new();

        for entry in std::fs::read_dir(&root).expect("ui source directory") {
            let path = entry.expect("directory entry").path();
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("read rust source");
            if path.file_name().and_then(|value| value.to_str()) == Some("components.rs") {
                continue;
            }
            for forbidden in [
                "FontId::proportional",
                "FontId::monospace",
                "Color32::LIGHT_RED",
                "Color32::YELLOW",
                "Color32::RED",
                "×",
                "●",
                "○",
                "▾",
                "▸",
                "↑",
                "↓",
            ] {
                if source.contains(forbidden) {
                    offenders.push(format!("{}: {}", path.display(), forbidden));
                }
            }
        }

        assert!(
            offenders.is_empty(),
            "P0 UI compliance offenders:\n{}",
            offenders.join("\n")
        );
    }
}
