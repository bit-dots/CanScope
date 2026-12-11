#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bench;
mod bench_scenarios;
mod chart;
pub mod config;
mod data;
mod fonts;
mod logging;
mod theme;
mod ui;
mod workspace;

use std::sync::Arc;

#[cfg(target_os = "macos")]
const APP_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/macos/icon_512x512.png");
#[cfg(target_os = "windows")]
const APP_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/windows-round/app.ico");
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const APP_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/icon.png");

fn app_icon() -> Result<Arc<egui::IconData>, image::ImageError> {
    let rgba = image::load_from_memory(APP_ICON_BYTES)?.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Arc::new(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime_log_filter = logging::initialize();
    let bench = bench::BenchConfig::from_args_and_env()?;
    let startup_files = app::StartupFiles::from_args(std::env::args_os());

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CanScope")
            .with_icon(app_icon()?)
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1000.0, 640.0]),
        renderer: eframe::Renderer::Wgpu,
        ..eframe::NativeOptions::default()
    };

    eframe::run_native(
        "CanScope",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(app::CanScopeApp::new(
                cc,
                bench,
                startup_files,
                runtime_log_filter.clone(),
            )))
        }),
    )?;
    if bench::exit_code() != 0 {
        return Err("one or more --bench measurements failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_platform_icons_decode_to_rgba() {
        let platform_icons: [(&str, &[u8]); 3] = [
            (
                "macOS",
                include_bytes!("../../../assets/icons/macos/icon_512x512.png"),
            ),
            (
                "Windows",
                include_bytes!("../../../assets/icons/windows-round/app.ico"),
            ),
            ("Linux", include_bytes!("../../../assets/icons/icon.png")),
        ];

        for (platform, bytes) in platform_icons {
            let image = image::load_from_memory(bytes)
                .unwrap_or_else(|error| panic!("failed to decode {platform} icon: {error}"))
                .to_rgba8();
            assert!(image.width() >= 128, "{platform} icon is too small");
            assert_eq!(
                image.width(),
                image.height(),
                "{platform} icon must be square"
            );
        }
    }

    #[test]
    fn runtime_icon_has_consistent_rgba_dimensions() {
        let icon = app_icon().expect("runtime icon should decode");
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        assert!(icon.width >= 128);
        assert_eq!(icon.width, icon.height);
    }
}
