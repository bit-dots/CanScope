use std::path::PathBuf;

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

pub fn load_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("assets/fonts");

    let sans_weights = [
        ("IBM Plex Sans 400", "IBMPlexSans-Regular.ttf"),
        ("IBM Plex Sans 500", "IBMPlexSans-Medium.ttf"),
        ("IBM Plex Sans 600", "IBMPlexSans-SemiBold.ttf"),
        ("IBM Plex Sans 700", "IBMPlexSans-Bold.ttf"),
    ];
    let mut available_sans_weights = Vec::new();
    for (name, file) in sans_weights {
        if register_font(&mut fonts, name, root.join("IBMPlexSans").join(file)) {
            available_sans_weights.push(name.to_string());
        }
    }

    let mono_weights = [
        ("JetBrains Mono 400", "JetBrainsMono-Regular.ttf"),
        ("JetBrains Mono 500", "JetBrainsMono-Medium.ttf"),
    ];
    let mut available_mono_weights = Vec::new();
    for (name, file) in mono_weights {
        if register_font(&mut fonts, name, root.join("JetBrainsMono").join(file)) {
            available_mono_weights.push(name.to_string());
        }
    }

    let cjk_regular = register_font(
        &mut fonts,
        "Noto Sans SC 400",
        root.join("NotoSansSC/NotoSansSC-Regular.ttf"),
    );
    let cjk_medium = register_font(
        &mut fonts,
        "Noto Sans SC 500",
        root.join("NotoSansSC/NotoSansSC-Medium.ttf"),
    );

    for (weight_name, preferred_name) in [
        ("IBM Plex Sans 400", "IBM Plex Sans 400"),
        ("IBM Plex Sans 500", "IBM Plex Sans 500"),
        ("IBM Plex Sans 600", "IBM Plex Sans 600"),
        ("IBM Plex Sans 700", "IBM Plex Sans 700"),
    ] {
        if available_sans_weights.is_empty() {
            continue;
        }
        let fallback_name = if available_sans_weights
            .iter()
            .any(|name| name == preferred_name)
        {
            preferred_name
        } else {
            available_sans_weights
                .iter()
                .map(String::as_str)
                .next()
                .unwrap_or(preferred_name)
        };
        let mut fallback = vec![fallback_name.to_string()];
        if cjk_medium
            && matches!(
                weight_name,
                "IBM Plex Sans 500" | "IBM Plex Sans 600" | "IBM Plex Sans 700"
            )
        {
            fallback.push("Noto Sans SC 500".to_string());
        } else if cjk_regular {
            fallback.push("Noto Sans SC 400".to_string());
        }
        fonts
            .families
            .insert(FontFamily::Name(Arc::from(weight_name)), fallback);
    }

    for (weight_name, preferred_name) in [
        ("JetBrains Mono 400", "JetBrains Mono 400"),
        ("JetBrains Mono 500", "JetBrains Mono 500"),
    ] {
        if available_mono_weights.is_empty() {
            continue;
        }
        let fallback_name = if available_mono_weights
            .iter()
            .any(|name| name == preferred_name)
        {
            preferred_name
        } else {
            available_mono_weights
                .iter()
                .map(String::as_str)
                .next()
                .unwrap_or(preferred_name)
        };
        let mut fallback = vec![fallback_name.to_string()];
        if cjk_medium && weight_name == "JetBrains Mono 500" {
            fallback.push("Noto Sans SC 500".to_string());
        } else if cjk_regular {
            fallback.push("Noto Sans SC 400".to_string());
        }
        fonts
            .families
            .insert(FontFamily::Name(Arc::from(weight_name)), fallback);
    }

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

    fonts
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

fn register_font(fonts: &mut FontDefinitions, name: &str, path: PathBuf) -> bool {
    match std::fs::read(&path) {
        Ok(bytes) => {
            fonts
                .font_data
                .insert(name.to_string(), FontData::from_owned(bytes).into());
            true
        }
        Err(error) => {
            tracing::warn!(
                path = %path.display(),
                error = %error,
                "font missing; using egui default fallback"
            );
            false
        }
    }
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
}
