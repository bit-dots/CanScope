use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

const SANS_FONT_FILES: [(&str, &'static [u8]); 4] = [
    (
        "IBM Plex Sans 400",
        include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Regular.ttf"),
    ),
    (
        "IBM Plex Sans 500",
        include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Medium.ttf"),
    ),
    (
        "IBM Plex Sans 600",
        include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-SemiBold.ttf"),
    ),
    (
        "IBM Plex Sans 700",
        include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Bold.ttf"),
    ),
];

const MONO_FONT_FILES: [(&str, &'static [u8]); 2] = [
    (
        "JetBrains Mono 400",
        include_bytes!("../../../assets/fonts/JetBrainsMono/JetBrainsMono-Regular.ttf"),
    ),
    (
        "JetBrains Mono 500",
        include_bytes!("../../../assets/fonts/JetBrainsMono/JetBrainsMono-Medium.ttf"),
    ),
];

const CJK_REGULAR_FONT: (&str, &[u8]) = (
    "Noto Sans SC 400",
    include_bytes!("../../../assets/fonts/NotoSansSC/NotoSansSC-Regular.ttf"),
);
const CJK_MEDIUM_FONT: (&str, &[u8]) = (
    "Noto Sans SC 500",
    include_bytes!("../../../assets/fonts/NotoSansSC/NotoSansSC-Medium.ttf"),
);

pub fn load_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let available_sans_weights = SANS_FONT_FILES
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect::<Vec<_>>();
    for (name, bytes) in SANS_FONT_FILES {
        register_font(&mut fonts, name, bytes);
    }

    let available_mono_weights = MONO_FONT_FILES
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect::<Vec<_>>();
    for (name, bytes) in MONO_FONT_FILES {
        register_font(&mut fonts, name, bytes);
    }

    register_font(&mut fonts, CJK_REGULAR_FONT.0, CJK_REGULAR_FONT.1);
    register_font(&mut fonts, CJK_MEDIUM_FONT.0, CJK_MEDIUM_FONT.1);
    let cjk_regular = fonts.font_data.contains_key(CJK_REGULAR_FONT.0);
    let cjk_medium = fonts.font_data.contains_key(CJK_MEDIUM_FONT.0);

    register_weight_families(
        &mut fonts,
        &[
            ("IBM Plex Sans 400", "IBM Plex Sans 400"),
            ("IBM Plex Sans 500", "IBM Plex Sans 500"),
            ("IBM Plex Sans 600", "IBM Plex Sans 600"),
            ("IBM Plex Sans 700", "IBM Plex Sans 700"),
        ],
        &available_sans_weights,
        FontFamily::Proportional,
        |weight| weight != "IBM Plex Sans 400",
        cjk_regular,
        cjk_medium,
    );
    register_weight_families(
        &mut fonts,
        &[
            ("JetBrains Mono 400", "JetBrains Mono 400"),
            ("JetBrains Mono 500", "JetBrains Mono 500"),
        ],
        &available_mono_weights,
        FontFamily::Monospace,
        |weight| weight == "JetBrains Mono 500",
        cjk_regular,
        cjk_medium,
    );

    prepend_font_family(
        &mut fonts,
        FontFamily::Proportional,
        &available_sans_weights,
        cjk_regular,
        cjk_medium,
    );
    prepend_font_family(
        &mut fonts,
        FontFamily::Monospace,
        &available_mono_weights,
        cjk_regular,
        cjk_medium,
    );

    register_cjk_families(&mut fonts, cjk_regular, cjk_medium);

    fonts
}

/// Register `Noto Sans SC 400/500` as named families.
///
/// Strings that mix CJK and Latin (e.g. "缓存估算: 0.0 MB") must use a single
/// font face: epaint gives every `TextFormat` section its own baseline, so a
/// sans label followed by a mono value drifts vertically. Noto Sans SC covers
/// Latin too, which lets such a string share one baseline.
fn register_cjk_families(fonts: &mut FontDefinitions, cjk_regular: bool, cjk_medium: bool) {
    let available: Vec<&str> = [
        ("Noto Sans SC 400", cjk_regular),
        ("Noto Sans SC 500", cjk_medium),
    ]
    .into_iter()
    .filter_map(|(name, present)| present.then_some(name))
    .collect();

    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    for preferred in ["Noto Sans SC 400", "Noto Sans SC 500"] {
        let mut chain = available
            .iter()
            .copied()
            .find(|name| *name == preferred)
            .or_else(|| available.first().copied())
            .map(|name| vec![name.to_string()])
            .unwrap_or_else(|| fallback.clone());
        if !available.is_empty() {
            for name in &fallback {
                if !chain.contains(name) {
                    chain.push(name.clone());
                }
            }
        }
        fonts
            .families
            .insert(FontFamily::Name(Arc::from(preferred)), chain);
    }
}

fn register_weight_families(
    fonts: &mut FontDefinitions,
    aliases: &[(&str, &str)],
    available_weights: &[String],
    default_family: FontFamily,
    use_cjk_medium: impl Fn(&str) -> bool,
    cjk_regular: bool,
    cjk_medium: bool,
) {
    for (weight_name, preferred_name) in aliases {
        let mut fallback = available_weights
            .iter()
            .find(|name| name == preferred_name)
            .or_else(|| available_weights.first())
            .map(|name| vec![name.clone()])
            .unwrap_or_else(|| {
                fonts
                    .families
                    .get(&default_family)
                    .cloned()
                    .unwrap_or_default()
            });

        if cjk_medium && use_cjk_medium(weight_name) {
            fallback.push("Noto Sans SC 500".to_string());
        } else if cjk_regular {
            fallback.push("Noto Sans SC 400".to_string());
        }
        fonts
            .families
            .insert(FontFamily::Name(Arc::from(*weight_name)), fallback);
    }
}

fn prepend_font_family(
    fonts: &mut FontDefinitions,
    family: FontFamily,
    weights: &[String],
    cjk_regular: bool,
    cjk_medium: bool,
) {
    let mut fallback = Vec::new();
    fallback.extend(weights.iter().cloned());
    if cjk_regular {
        fallback.push("Noto Sans SC 400".to_string());
    }
    if cjk_medium {
        fallback.push("Noto Sans SC 500".to_string());
    }
    if let Some(existing) = fonts.families.get(&family).cloned() {
        for name in existing {
            if !fallback.contains(&name) {
                fallback.push(name);
            }
        }
        fonts.families.insert(family, fallback);
    }
}

fn register_font(fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]) {
    fonts
        .font_data
        .insert(name.to_string(), FontData::from_static(bytes).into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{FontFamily, FontId};

    #[test]
    fn bundled_font_families_are_registered_in_priority_order() {
        let fonts = load_font_definitions();

        let proportional = fonts
            .families
            .get(&FontFamily::Proportional)
            .expect("proportional family");
        let monospace = fonts
            .families
            .get(&FontFamily::Monospace)
            .expect("monospace family");

        assert_eq!(
            proportional.first().map(String::as_str),
            Some("IBM Plex Sans 400")
        );
        assert_eq!(
            monospace.first().map(String::as_str),
            Some("JetBrains Mono 400")
        );
        assert!(fonts.font_data.contains_key("IBM Plex Sans 400"));
        assert!(fonts.font_data.contains_key("JetBrains Mono 400"));
        assert!(fonts.font_data.contains_key("Noto Sans SC 400"));
    }

    #[test]
    fn bundled_fonts_have_latin_and_cjk_glyphs() {
        let proportional = FontId::new(13.0, FontFamily::Proportional);
        let monospace = FontId::new(11.0, FontFamily::Monospace);
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| {
                ui.ctx().set_fonts(load_font_definitions());
                ui.ctx().fonts_mut(|fonts| {
                    assert!(fonts.has_glyphs(&proportional, "CanScope 123"));
                    assert!(fonts.has_glyphs(&proportional, "中文信号"));
                    assert!(fonts.has_glyphs(&monospace, "0x7E8 123 ABC"));
                    assert!(fonts.has_glyphs(&monospace, "中文信号"));
                });
            });
        harness.run();
    }

    #[test]
    fn cjk_named_families_are_registered() {
        let fonts = load_font_definitions();
        for name in ["Noto Sans SC 400", "Noto Sans SC 500"] {
            let chain = fonts
                .families
                .get(&FontFamily::Name(Arc::from(name)))
                .unwrap_or_else(|| panic!("{name} family should be registered"));
            assert!(
                chain.iter().any(|font| font.starts_with("Noto Sans SC")),
                "{name} should lead with a bundled CJK font: {chain:?}"
            );
        }
    }

    #[test]
    fn missing_custom_fonts_keep_named_families_on_egui_defaults() {
        let mut fonts = FontDefinitions::default();
        let proportional = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .expect("default proportional family");
        let monospace = fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .expect("default monospace family");

        register_weight_families(
            &mut fonts,
            &[("IBM Plex Sans 400", "IBM Plex Sans 400")],
            &[],
            FontFamily::Proportional,
            |_| false,
            false,
            false,
        );
        register_weight_families(
            &mut fonts,
            &[("JetBrains Mono 400", "JetBrains Mono 400")],
            &[],
            FontFamily::Monospace,
            |_| false,
            false,
            false,
        );

        assert_eq!(
            fonts
                .families
                .get(&FontFamily::Name(Arc::from("IBM Plex Sans 400"))),
            Some(&proportional)
        );
        assert_eq!(
            fonts
                .families
                .get(&FontFamily::Name(Arc::from("JetBrains Mono 400"))),
            Some(&monospace)
        );
    }
}
