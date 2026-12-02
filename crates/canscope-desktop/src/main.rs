mod app;
mod chart;
mod config;
mod data;
mod fonts;
mod theme;
mod ui;
mod workspace;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CanScope")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1000.0, 640.0]),
        renderer: eframe::Renderer::Wgpu,
        ..eframe::NativeOptions::default()
    };

    eframe::run_native(
        "CanScope",
        native_options,
        Box::new(|cc| Ok(Box::new(app::CanScopeApp::new(cc)))),
    )
}
