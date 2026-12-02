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

    for (weight_name, font_name) in [
        ("IBM Plex Sans 400", "IBM Plex Sans 400"),
        ("IBM Plex Sans 500", "IBM Plex Sans 500"),
        ("IBM Plex Sans 600", "IBM Plex Sans 600"),
        ("IBM Plex Sans 700", "IBM Plex Sans 700"),
    ] {
        let mut fallback = vec![font_name.to_string()];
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

    for (weight_name, font_name) in [
        ("JetBrains Mono 400", "JetBrains Mono 400"),
        ("JetBrains Mono 500", "JetBrains Mono 500"),
    ] {
        let mut fallback = vec![font_name.to_string()];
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
    }
    fonts.families.insert(family, fallback);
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
