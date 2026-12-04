use std::sync::Arc;

use egui::{Color32, CornerRadius, FontFamily, FontId, Style, TextStyle, Theme, Visuals};

pub const BG_PRIMARY: Color32 = Color32::from_rgb(24, 26, 27);
pub const BG_SECONDARY: Color32 = Color32::from_rgb(32, 35, 36);
pub const BG_TERTIARY: Color32 = Color32::from_rgb(40, 44, 45);
pub const BORDER: Color32 = Color32::from_rgb(57, 62, 63);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 229, 227);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(161, 168, 165);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(127, 136, 133);
pub const ACCENT: Color32 = Color32::from_rgb(198, 138, 74);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(212, 154, 91);
#[allow(dead_code)]
pub const ACCENT_FOREGROUND: Color32 = BG_PRIMARY;
pub const FOCUS_RING: Color32 = ACCENT;
pub const SUCCESS: Color32 = Color32::from_rgb(100, 167, 123);
pub const WARNING: Color32 = Color32::from_rgb(212, 160, 76);
pub const ERROR: Color32 = Color32::from_rgb(215, 116, 110);
pub const CHART_CYAN: Color32 = Color32::from_rgb(83, 207, 255);
pub const CHART_ORANGE: Color32 = Color32::from_rgb(255, 170, 95);
pub const CHANGE_BYTE_BG: Color32 = Color32::from_rgb(170, 92, 40);
pub const OVERLAY_BG: Color32 = Color32::from_black_alpha(190);
pub const TOOLBAR_HEIGHT: f32 = 40.0;
pub const FILTER_BAR_HEIGHT: f32 = 30.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const TABLE_ROW_HEIGHT: f32 = 28.0;

pub fn signal_color(color: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3])
}

pub fn sans_font(size: f32, weight: u16) -> FontId {
    let name = match weight {
        700 => "IBM Plex Sans 700",
        600 => "IBM Plex Sans 600",
        500 => "IBM Plex Sans 500",
        _ => "IBM Plex Sans 400",
    };
    FontId::new(size, FontFamily::Name(Arc::from(name)))
}

pub fn mono_font(size: f32, weight: u16) -> FontId {
    let name = if weight >= 500 {
        "JetBrains Mono 500"
    } else {
        "JetBrains Mono 400"
    };
    FontId::new(size, FontFamily::Name(Arc::from(name)))
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.weak_text_alpha = 0.72;
    visuals.weak_text_color = Some(TEXT_MUTED);
    visuals.panel_fill = BG_PRIMARY;
    visuals.window_fill = BG_SECONDARY;
    visuals.extreme_bg_color = BG_PRIMARY;
    visuals.faint_bg_color = BG_TERTIARY;
    visuals.code_bg_color = BG_TERTIARY;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke.color = ACCENT_HOVER;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = ERROR;
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.text_edit_bg_color = Some(BG_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_stroke = egui::Stroke::new(1.0, BORDER);
    }
    visuals.widgets.inactive.fg_stroke.color = TEXT_SECONDARY;
    visuals.widgets.hovered.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.active.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.open.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.noninteractive.fg_stroke.color = TEXT_MUTED;

    let mut style = Style {
        visuals,
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(8);
    style.spacing.button_padding = egui::vec2(8.0, 6.0);
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Name(Arc::from("IBM Plex Sans 400"))),
        ),
        (TextStyle::Body, sans_font(13.0, 500)),
        (
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Name(Arc::from("IBM Plex Sans 600"))),
        ),
        (
            TextStyle::Heading,
            FontId::new(16.0, FontFamily::Name(Arc::from("IBM Plex Sans 600"))),
        ),
        (TextStyle::Monospace, mono_font(11.0, 400)),
        (TextStyle::Name(Arc::from("h1")), sans_font(32.0, 600)),
        (
            TextStyle::Name(Arc::from("panel_title")),
            sans_font(14.0, 600),
        ),
        (
            TextStyle::Name(Arc::from("mono_small")),
            mono_font(10.0, 400),
        ),
        (TextStyle::Name(Arc::from("micro")), sans_font(10.0, 500)),
    ]
    .into();
    ctx.set_style_of(Theme::Dark, style);
    ctx.set_theme(Theme::Dark);
}
