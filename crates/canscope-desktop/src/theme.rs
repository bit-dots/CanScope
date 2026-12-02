use egui::{Color32, CornerRadius, FontId, Style, TextStyle, Theme, Visuals};

pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(24, 26, 27);
    visuals.window_fill = Color32::from_rgb(32, 35, 36);
    visuals.extreme_bg_color = Color32::from_rgb(24, 26, 27);
    visuals.faint_bg_color = Color32::from_rgb(40, 44, 45);
    visuals.code_bg_color = Color32::from_rgb(40, 44, 45);
    visuals.selection.bg_fill = Color32::from_rgb(198, 138, 74);
    visuals.selection.stroke.color = Color32::from_rgb(212, 154, 91);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    let mut style = Style {
        visuals,
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(8);
    style.spacing.button_padding = egui::vec2(8.0, 6.0);
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, FontId::proportional(16.0)),
        (TextStyle::Monospace, FontId::monospace(11.0)),
    ]
    .into();
    ctx.set_style_of(Theme::Dark, style);
}
