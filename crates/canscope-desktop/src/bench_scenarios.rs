use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use canscope_app_core::ChartSignalRef;
use serde_json::json;

use crate::data::session_runtime::SessionRuntime;
use crate::ui::frame_table;

struct TempDirectory(PathBuf);

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn run() -> Result<serde_json::Value, String> {
    let directory =
        std::env::temp_dir().join(format!("canscope_unified_bench_{}", std::process::id()));
    fs::create_dir_all(&directory)
        .map_err(|error| format!("failed to create benchmark directory: {error}"))?;
    let _directory = TempDirectory(directory.clone());
    let trace_path = directory.join("trace.asc");
    let dbc_path = directory.join("engine.dbc");
    let cache_dir = directory.join("cache");
    fs::create_dir_all(&cache_dir)
        .map_err(|error| format!("failed to create benchmark cache directory: {error}"))?;
    write_trace(&trace_path)?;
    write_dbc(&dbc_path)?;

    let mut runtime = SessionRuntime::default();
    runtime.begin_add_asc(&trace_path, &cache_dir);
    wait_for_indexing(&mut runtime)?;
    let parsed_dbc = canscope_dbc::parse_dbc(&dbc_path)
        .map_err(|error| format!("failed to parse benchmark DBC: {error}"))?;
    runtime
        .import_parsed_dbc(&dbc_path, parsed_dbc)
        .map_err(|error| format!("failed to load benchmark DBC: {error}"))?;
    runtime
        .bind_dbc(0, true, vec![dbc_path])
        .map_err(|error| format!("failed to bind benchmark DBC: {error}"))?;

    let source_query = frame_table::benchmark_source_query_latency(&runtime, 30)?;
    let table_scroll = frame_table::benchmark_scroll_p95()?;
    let playback_tick = benchmark_playback_ticks(&mut runtime)?;

    Ok(json!({
        "fixture": {
            "trace_rows": 100_000,
            "dbc_signals": 50,
        },
        "frame_table_scroll": table_scroll,
        "source_query": source_query,
        "playback_tick": playback_tick,
    }))
}

fn write_trace(path: &Path) -> Result<(), String> {
    let mut asc = String::from(
        "date Wed Dec 31 13:15:30 2025\nbase hex  timestamps absolute\ninternal events logged\nBegin Triggerblock Wed Dec 31 13:15:30 2025\n",
    );
    for index in 0..100_000 {
        writeln!(
            &mut asc,
            "   {:.6} 1  100             Rx   d 8 00 00 00 00 00 00 00 00",
            index as f64 / 1000.0
        )
        .map_err(|error| format!("failed to generate benchmark ASC: {error}"))?;
    }
    asc.push_str("End Triggerblock\n");
    fs::write(path, asc).map_err(|error| format!("failed to write benchmark ASC: {error}"))
}

fn write_dbc(path: &Path) -> Result<(), String> {
    let mut dbc = String::from("BO_ 256 Engine: 8 ECU\n");
    for index in 0..50 {
        writeln!(
            &mut dbc,
            " SG_ Signal{index:02} : 0|1@1+ (1,0) [0|1] \"\" ECU"
        )
        .map_err(|error| format!("failed to generate benchmark DBC: {error}"))?;
    }
    fs::write(path, dbc).map_err(|error| format!("failed to write benchmark DBC: {error}"))
}

fn wait_for_indexing(runtime: &mut SessionRuntime) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if runtime
            .poll_index_task()
            .map_err(|error| format!("benchmark ASC indexing failed: {error}"))?
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("benchmark ASC indexing timed out".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn benchmark_playback_ticks(runtime: &mut SessionRuntime) -> Result<serde_json::Value, String> {
    let signals = runtime.dbc_signals(0);
    if signals.len() != 50 {
        return Err(format!(
            "expected 50 benchmark DBC signals, found {}",
            signals.len()
        ));
    }
    let mut results = Vec::new();
    for selected_count in [1, 50] {
        runtime.stop();
        let selected_signals: Vec<ChartSignalRef> = signals[..selected_count].to_vec();
        runtime
            .select_signals(selected_signals)
            .map_err(|error| format!("failed to select benchmark signals: {error}"))?;
        runtime
            .play()
            .map_err(|error| format!("failed to start benchmark playback: {error}"))?;
        let start = Instant::now();
        let mut samples_ms = Vec::with_capacity(100);
        for sample in 0..100 {
            let target = start + Duration::from_millis(sample * 10);
            let tick_started = Instant::now();
            runtime
                .tick(target)
                .map_err(|error| format!("benchmark playback tick failed: {error}"))?;
            samples_ms.push(tick_started.elapsed().as_secs_f64() * 1000.0);
        }
        samples_ms.sort_by(f64::total_cmp);
        results.push(json!({
            "selected_signals": selected_count,
            "samples": samples_ms.len(),
            "p50_ms": crate::bench::percentile(&samples_ms, 0.50),
            "p95_ms": crate::bench::percentile(&samples_ms, 0.95),
        }));
    }
    runtime.stop();
    Ok(json!({
        "rate_hz": 100,
        "signal_counts": results,
    }))
}
