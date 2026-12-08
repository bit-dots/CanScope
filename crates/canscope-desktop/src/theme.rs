use std::sync::Arc;

use canscope_app_core::ThemePreference;
use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Style, TextStyle, Theme, Visuals};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg_primary: Color32,
    pub bg_secondary: Color32,
    pub bg_tertiary: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_foreground: Color32,
    pub focus_ring: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub chart_cyan: Color32,
    pub chart_orange: Color32,
    pub change_byte_bg: Color32,
    pub overlay_bg: Color32,
}

const DARK_PALETTE: Palette = Palette {
    bg_primary: BG_PRIMARY,
    bg_secondary: BG_SECONDARY,
    bg_tertiary: BG_TERTIARY,
    border: BORDER,
    text_primary: TEXT_PRIMARY,
    text_secondary: TEXT_SECONDARY,
    text_muted: TEXT_MUTED,
    accent: ACCENT,
    accent_hover: ACCENT_HOVER,
    accent_foreground: ACCENT_FOREGROUND,
    focus_ring: FOCUS_RING,
    success: SUCCESS,
    warning: WARNING,
    error: ERROR,
    chart_cyan: CHART_CYAN,
    chart_orange: CHART_ORANGE,
    change_byte_bg: CHANGE_BYTE_BG,
    overlay_bg: OVERLAY_BG,
};

const LIGHT_PALETTE: Palette = Palette {
    bg_primary: Color32::from_rgb(247, 247, 243),
    bg_secondary: Color32::from_rgb(237, 238, 233),
    bg_tertiary: Color32::from_rgb(224, 226, 220),
    border: Color32::from_rgb(192, 198, 190),
    text_primary: Color32::from_rgb(35, 40, 37),
    text_secondary: Color32::from_rgb(83, 91, 85),
    text_muted: Color32::from_rgb(104, 113, 106),
    accent: Color32::from_rgb(156, 91, 35),
    accent_hover: Color32::from_rgb(132, 73, 26),
    accent_foreground: Color32::WHITE,
    focus_ring: Color32::from_rgb(156, 91, 35),
    success: Color32::from_rgb(47, 112, 73),
    warning: Color32::from_rgb(138, 91, 17),
    error: Color32::from_rgb(174, 59, 54),
    chart_cyan: Color32::from_rgb(0, 112, 143),
    chart_orange: Color32::from_rgb(174, 84, 24),
    change_byte_bg: Color32::from_rgb(246, 218, 196),
    overlay_bg: Color32::from_black_alpha(96),
};

pub fn palette(ctx: &Context) -> &'static Palette {
    match ctx.theme() {
        Theme::Dark => &DARK_PALETTE,
        Theme::Light => &LIGHT_PALETTE,
    }
}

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

/// Font for strings that mix CJK and Latin (e.g. statusbar labels).
/// Noto Sans SC covers both scripts, so every glyph shares one baseline.
pub fn cjk_font(size: f32, weight: u16) -> FontId {
    let name = if weight >= 500 {
        "Noto Sans SC 500"
    } else {
        "Noto Sans SC 400"
    };
    FontId::new(size, FontFamily::Name(Arc::from(name)))
}

pub fn apply_theme(ctx: &Context, preference: ThemePreference) {
    ctx.set_style_of(Theme::Dark, style_for(&DARK_PALETTE, true));
    ctx.set_style_of(Theme::Light, style_for(&LIGHT_PALETTE, false));
    ctx.set_theme(match preference {
        ThemePreference::Dark => egui::ThemePreference::Dark,
        ThemePreference::Light => egui::ThemePreference::Light,
        ThemePreference::System => egui::ThemePreference::System,
    });
}

fn style_for(palette: &Palette, dark: bool) -> Style {
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(palette.text_primary);
    visuals.weak_text_alpha = 0.72;
    visuals.weak_text_color = Some(palette.text_muted);
    visuals.panel_fill = palette.bg_primary;
    visuals.window_fill = palette.bg_secondary;
    visuals.extreme_bg_color = palette.bg_primary;
    visuals.faint_bg_color = palette.bg_tertiary;
    visuals.code_bg_color = palette.bg_tertiary;
    visuals.selection.bg_fill = palette.accent;
    visuals.selection.stroke.color = palette.accent_hover;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.error;
    visuals.window_stroke = egui::Stroke::new(1.0, palette.border);
    visuals.hyperlink_color = palette.accent_hover;
    visuals.text_edit_bg_color = Some(palette.bg_primary);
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
        widget.bg_stroke = egui::Stroke::new(1.0, palette.border);
    }
    visuals.widgets.inactive.fg_stroke.color = palette.text_secondary;
    visuals.widgets.hovered.fg_stroke.color = palette.text_primary;
    visuals.widgets.active.fg_stroke.color = palette.text_primary;
    visuals.widgets.open.fg_stroke.color = palette.text_primary;
    visuals.widgets.noninteractive.fg_stroke.color = palette.text_muted;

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
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applying_light_theme_changes_palette_and_widgets() {
        let context = Context::default();
        apply_theme(&context, ThemePreference::Light);
        assert_eq!(context.theme(), Theme::Light);
        assert_eq!(palette(&context), &LIGHT_PALETTE);
        assert_eq!(
            context.global_style().visuals.panel_fill,
            LIGHT_PALETTE.bg_primary
        );
    }

    #[test]
    fn system_theme_tracks_native_theme_changes_and_defaults_to_dark() {
        let context = Context::default();
        apply_theme(&context, ThemePreference::System);
        assert_eq!(context.theme(), Theme::Dark);

        for system_theme in [Theme::Light, Theme::Dark] {
            let mut output = context.run_ui(
                egui::RawInput {
                    system_theme: Some(system_theme),
                    ..Default::default()
                },
                |_| {},
            );
            output.textures_delta.clear();
            assert_eq!(context.theme(), system_theme);
            assert_eq!(
                palette(&context),
                match system_theme {
                    Theme::Dark => &DARK_PALETTE,
                    Theme::Light => &LIGHT_PALETTE,
                }
            );
        }
    }

    #[test]
    fn palettes_meet_text_and_data_contrast_requirements() {
        fn luminance(color: Color32) -> f32 {
            let channel = |value: u8| {
                let value = value as f32 / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
        }

        fn contrast_ratio(foreground: Color32, background: Color32) -> f32 {
            let (lighter, darker) = {
                let foreground = luminance(foreground);
                let background = luminance(background);
                if foreground >= background {
                    (foreground, background)
                } else {
                    (background, foreground)
                }
            };
            (lighter + 0.05) / (darker + 0.05)
        }

        for palette in [&DARK_PALETTE, &LIGHT_PALETTE] {
            for foreground in [
                palette.text_primary,
                palette.text_secondary,
                palette.text_muted,
                palette.success,
                palette.warning,
                palette.error,
                palette.chart_cyan,
                palette.chart_orange,
            ] {
                assert!(
                    contrast_ratio(foreground, palette.bg_primary) >= 4.5,
                    "foreground {foreground:?} does not meet 4.5:1 contrast"
                );
            }
            assert!(contrast_ratio(palette.accent_foreground, palette.accent) >= 4.5);
        }
    }
}
