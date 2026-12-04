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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime_log_filter = logging::initialize();
    let bench = bench::BenchConfig::from_args_and_env()?;
    let startup_files = app::StartupFiles::from_args(std::env::args_os());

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
