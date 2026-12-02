use std::path::PathBuf;

use egui::{FontData, FontDefinitions, FontFamily};

pub fn load_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("assets/fonts");

    let proportional_font = register_font(
        &mut fonts,
        "IBM Plex Sans",
        root.join("IBMPlexSans/IBMPlexSans-Regular.ttf"),
    );
    let monospace_font = register_font(
        &mut fonts,
        "JetBrains Mono",
        root.join("JetBrainsMono/JetBrainsMono-Regular.ttf"),
    );
    let cjk_font = register_font(
        &mut fonts,
        "Noto Sans SC",
        root.join("NotoSansSC/NotoSansSC-Regular.ttf"),
    );

    if proportional_font {
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "IBM Plex Sans".to_string());
    }
    if cjk_font {
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("Noto Sans SC".to_string());
    }
    if monospace_font {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "JetBrains Mono".to_string());
    }
    if cjk_font {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("Noto Sans SC".to_string());
    }

    fonts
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
