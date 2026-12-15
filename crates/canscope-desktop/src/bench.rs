use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RANGE_CHANGE_INTERVAL_FRAMES: usize = 60;
static BENCH_EXIT_CODE: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Copy, Debug)]
pub struct BenchConfig {
    pub series_count: usize,
    pub rate_hz: f64,
    pub duration: Option<Duration>,
    pub frame_limit: usize,
}

impl BenchConfig {
    pub fn from_args_and_env() -> Result<Option<Self>, String> {
        let bench = std::env::args().any(|arg| arg == "--bench");
        let default_series_count = if bench { 100 } else { 8 };
        let series_count = parse_env("CANSCOPE_BENCH_SERIES", default_series_count)?.clamp(1, 100);
        let rate_hz = parse_env("CANSCOPE_BENCH_RATE", 100.0f64)?;
        if !rate_hz.is_finite() || rate_hz <= 0.0 {
            return Err("CANSCOPE_BENCH_RATE must be a finite positive number".to_string());
        }
        if rate_hz > 1000.0 {
            return Err("CANSCOPE_BENCH_RATE must not exceed 1000".to_string());
        }
        let duration = if bench {
            match std::env::var("CANSCOPE_BENCH_SECONDS") {
                Ok(value) => {
                    let seconds = value
                        .parse::<f64>()
                        .map_err(|_| "CANSCOPE_BENCH_SECONDS must be a number".to_string())?;
                    if !seconds.is_finite() || seconds <= 0.0 {
                        return Err(
                            "CANSCOPE_BENCH_SECONDS must be a finite positive number".to_string()
                        );
                    }
                    Some(Duration::try_from_secs_f64(seconds).map_err(|_| {
                        "CANSCOPE_BENCH_SECONDS is outside the supported duration".to_string()
                    })?)
                }
                Err(std::env::VarError::NotPresent) => None,
                Err(error) => {
                    return Err(format!("failed to read CANSCOPE_BENCH_SECONDS: {error}"));
                }
            }
        } else {
            None
        };

        Ok(bench.then_some(Self {
            series_count,
            rate_hz,
            duration,
            frame_limit: 300,
        }))
    }
}

fn parse_env<T>(name: &str, default: T) -> Result<T, String>
where
    T: std::str::FromStr,
{
    match std::env::var(name) {
        Ok(value) => value
            .parse()
            .map_err(|_| format!("{name} has an invalid value")),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(format!("failed to read {name}: {error}")),
    }
}

#[derive(Default)]
struct Samples {
    frames: Vec<FrameSamples>,
    query_ms: Vec<f64>,
    query_count: u64,
    pipeline_builds: u64,
    instance_buffer_allocations: u64,
    instance_buffer_writes: u64,
    interactive_x_range_changes: u64,
}

#[derive(Default)]
struct FrameSamples {
    update_ms: Option<f64>,
    prepare_ms: Option<f64>,
    paint_ms: Option<f64>,
}

#[derive(Default)]
pub struct BenchMetrics {
    samples: Mutex<Samples>,
    current_frame: AtomicUsize,
}

impl BenchMetrics {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn record_update(&self, frame_index: usize, elapsed: Duration) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        samples
            .frames
            .resize_with(frame_index + 1, FrameSamples::default);
        samples.frames[frame_index].update_ms = Some(elapsed.as_secs_f64() * 1000.0);
        self.current_frame.store(frame_index, Ordering::Release);
    }

    pub fn record_prepare(&self, elapsed: Duration) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        if let Some(frame) = samples
            .frames
            .get_mut(self.current_frame.load(Ordering::Acquire))
        {
            frame.prepare_ms = Some(elapsed.as_secs_f64() * 1000.0);
        }
    }

    pub fn record_paint(&self, elapsed: Duration) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        if let Some(frame) = samples
            .frames
            .get_mut(self.current_frame.load(Ordering::Acquire))
        {
            frame.paint_ms = Some(elapsed.as_secs_f64() * 1000.0);
        }
    }

    pub fn record_query(&self, elapsed: Duration) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        samples.query_count = samples.query_count.saturating_add(1);
        samples.query_ms.push(elapsed.as_secs_f64() * 1000.0);
    }

    pub fn record_gpu_resource_changes(&self, pipeline: bool, allocation: bool, write: bool) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        samples.pipeline_builds += u64::from(pipeline);
        samples.instance_buffer_allocations += u64::from(allocation);
        samples.instance_buffer_writes += u64::from(write);
    }

    pub fn record_interactive_x_range_change(&self) {
        let mut samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        samples.interactive_x_range_changes = samples.interactive_x_range_changes.saturating_add(1);
    }

    pub fn report(&self, frames: usize, config: BenchConfig) -> serde_json::Value {
        let samples = self
            .samples
            .lock()
            .expect("benchmark metrics lock poisoned");
        let query_total_ms: f64 = samples.query_ms.iter().sum();
        let updates: Vec<_> = samples
            .frames
            .iter()
            .filter_map(|frame| frame.update_ms)
            .collect();
        let prepares: Vec<_> = samples
            .frames
            .iter()
            .filter_map(|frame| frame.prepare_ms)
            .collect();
        let paints: Vec<_> = samples
            .frames
            .iter()
            .filter_map(|frame| frame.paint_ms)
            .collect();
        let frame_totals: Vec<_> = samples
            .frames
            .iter()
            .filter_map(|frame| Some(frame.update_ms? + frame.prepare_ms? + frame.paint_ms?))
            .collect();
        serde_json::json!({
            "frames": frames,
            "series": config.series_count,
            "rate_hz": config.rate_hz,
            "update_ms": distribution(&updates),
            "prepare_ms": distribution(&prepares),
            "paint_ms": distribution(&paints),
            "frame_total_ms": distribution(&frame_totals),
            "frame_total_samples": frame_totals.len(),
            "prepare_samples": prepares.len(),
            "paint_samples": paints.len(),
            "gpu_resources": {
                "pipeline_builds": samples.pipeline_builds,
                "instance_buffer_allocations": samples.instance_buffer_allocations,
                "instance_buffer_writes": samples.instance_buffer_writes,
            },
            "interactive_x_range_changes": samples.interactive_x_range_changes,
            "query": {
                "count": samples.query_count,
                "total_ms": query_total_ms,
                "p50_ms": percentile(&samples.query_ms, 0.50),
                "p95_ms": percentile(&samples.query_ms, 0.95),
            },
            "exit_code": 0,
        })
    }
}

pub struct BenchRun {
    pub config: BenchConfig,
    pub metrics: Arc<BenchMetrics>,
    started: Option<Instant>,
    frames: usize,
    reported: bool,
    extended_result: Option<Arc<Mutex<Option<Result<serde_json::Value, String>>>>>,
    extended_worker: Option<JoinHandle<()>>,
}

impl BenchRun {
    pub fn new(config: BenchConfig) -> Self {
        Self {
            config,
            metrics: BenchMetrics::shared(),
            started: None,
            frames: 0,
            reported: false,
            extended_result: None,
            extended_worker: None,
        }
    }

    pub fn new_with_extended(config: BenchConfig, ctx: egui::Context) -> Self {
        let mut run = Self::new(config);
        let result = Arc::new(Mutex::new(None));
        let worker_result = Arc::clone(&result);
        match std::thread::Builder::new()
            .name("canscope-bench-scenarios".into())
            .spawn(move || {
                let result = crate::bench_scenarios::run();
                *worker_result
                    .lock()
                    .expect("benchmark result lock poisoned") = Some(result);
                ctx.request_repaint();
            }) {
            Ok(worker) => run.extended_worker = Some(worker),
            Err(error) => {
                *result.lock().expect("benchmark result lock poisoned") =
                    Some(Err(format!("failed to start benchmark worker: {error}")));
            }
        }
        run.extended_result = Some(result);
        run
    }

    fn chart_complete(&self) -> bool {
        self.config
            .duration
            .zip(self.started)
            .is_some_and(|(duration, started)| started.elapsed() >= duration)
            || (self.config.duration.is_none() && self.frames >= self.config.frame_limit)
    }

    fn extended_complete(&self) -> bool {
        self.extended_result.as_ref().is_none_or(|result| {
            result
                .lock()
                .expect("benchmark result lock poisoned")
                .is_some()
                || self
                    .extended_worker
                    .as_ref()
                    .is_some_and(JoinHandle::is_finished)
        })
    }

    pub fn complete(&self) -> bool {
        self.chart_complete() && self.extended_complete()
    }

    pub fn record_frame(&mut self, elapsed: Duration) {
        if self.chart_complete() {
            return;
        }
        self.started.get_or_insert_with(Instant::now);
        self.metrics.record_update(self.frames, elapsed);
        self.frames = self.frames.saturating_add(1);
    }

    pub fn interactive_x_range_delta(&self) -> Option<f64> {
        if self.chart_complete()
            || self.frames == 0
            || !self.frames.is_multiple_of(RANGE_CHANGE_INTERVAL_FRAMES)
        {
            return None;
        }
        Some(if self.frames / RANGE_CHANGE_INTERVAL_FRAMES % 2 == 1 {
            0.05
        } else {
            -0.05
        })
    }

    pub fn report(&self) -> serde_json::Value {
        let mut report = self.metrics.report(self.frames, self.config);
        if let Some(result) = &self.extended_result {
            let result = result
                .lock()
                .expect("benchmark result lock poisoned")
                .clone();
            match result {
                Some(Ok(value)) => report["extended"] = value,
                Some(Err(error)) => {
                    report["extended"] = serde_json::json!({ "error": error });
                    report["exit_code"] = serde_json::json!(1);
                }
                None => {
                    report["extended"] =
                        serde_json::json!({ "error": "benchmark worker stopped without a result" });
                    report["exit_code"] = serde_json::json!(1);
                }
            }
        }
        report
    }

    pub fn take_report(&mut self) -> Option<serde_json::Value> {
        if self.reported {
            return None;
        }
        self.reported = true;
        let report = self.report();
        BENCH_EXIT_CODE.store(
            report["exit_code"].as_i64().unwrap_or(1) as i32,
            Ordering::Release,
        );
        Some(report)
    }
}

pub fn exit_code() -> i32 {
    BENCH_EXIT_CODE.load(Ordering::Acquire)
}

fn distribution(values: &[f64]) -> serde_json::Value {
    serde_json::json!({
        "p50": percentile(values, 0.50),
        "p95": percentile(values, 0.95),
    })
}

pub(crate) fn percentile(values: &[f64], quantile: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = (sorted.len() as f64 * quantile).ceil() as usize - 1;
    sorted[index.min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::FrameRow;
    use canscope_core::CanFrame;

    #[test]
    fn percentile_uses_nearest_rank_for_small_samples() {
        assert_eq!(percentile(&[4.0, 1.0, 3.0, 2.0], 0.50), 2.0);
        assert_eq!(percentile(&[4.0, 1.0, 3.0, 2.0], 0.95), 4.0);
        assert_eq!(percentile(&[], 0.95), 0.0);
    }

    #[test]
    fn report_contains_frame_and_query_statistics() {
        let config = BenchConfig {
            series_count: 100,
            rate_hz: 100.0,
            duration: None,
            frame_limit: 300,
        };
        let metrics = BenchMetrics::default();
        metrics.record_update(0, Duration::from_millis(2));
        metrics.record_prepare(Duration::from_micros(500));
        metrics.record_paint(Duration::from_micros(250));
        metrics.record_query(Duration::from_micros(500));
        metrics.record_gpu_resource_changes(false, false, true);
        metrics.record_interactive_x_range_change();

        let report = metrics.report(1, config);
        assert_eq!(report["frames"], 1);
        assert_eq!(report["update_ms"]["p50"], 2.0);
        assert_eq!(report["frame_total_ms"]["p50"], 2.75);
        assert_eq!(report["frame_total_samples"], 1);
        assert_eq!(report["query"]["count"], 1);
        assert_eq!(report["query"]["total_ms"], 0.5);
        assert_eq!(report["gpu_resources"]["pipeline_builds"], 0);
        assert_eq!(report["gpu_resources"]["instance_buffer_writes"], 1);
        assert_eq!(report["interactive_x_range_changes"], 1);
        assert_eq!(report["exit_code"], 0);
    }

    #[test]
    fn benchmark_requests_alternating_x_range_changes_every_sixty_frames() {
        let mut run = BenchRun::new(BenchConfig {
            series_count: 100,
            rate_hz: 100.0,
            duration: None,
            frame_limit: 300,
        });
        assert_eq!(run.interactive_x_range_delta(), None);
        for _ in 0..60 {
            run.record_frame(Duration::ZERO);
        }
        assert_eq!(run.interactive_x_range_delta(), Some(0.05));
        for _ in 0..60 {
            run.record_frame(Duration::ZERO);
        }
        assert_eq!(run.interactive_x_range_delta(), Some(-0.05));
    }

    #[test]
    fn default_benchmark_stops_after_frame_limit() {
        let mut run = BenchRun::new(BenchConfig {
            series_count: 100,
            rate_hz: 100.0,
            duration: None,
            frame_limit: 300,
        });
        assert!(!run.complete());
        for _ in 0..300 {
            run.record_frame(Duration::ZERO);
        }
        assert!(run.complete());
        assert_eq!(run.report()["frames"], 300);
        assert!(run.take_report().is_some());
        assert!(run.take_report().is_none());
    }

    #[test]
    #[ignore = "manual unified table, SourceQuery, and playback benchmark"]
    fn benchmark_unified_suite_reports_all_requested_metrics() {
        let mut run = BenchRun::new_with_extended(
            BenchConfig {
                series_count: 100,
                rate_hz: 100.0,
                duration: None,
                frame_limit: 1,
            },
            egui::Context::default(),
        );
        while !run.complete() {
            run.record_frame(Duration::from_millis(1));
            std::thread::sleep(Duration::from_millis(1));
        }
        let report = run.take_report().unwrap();
        println!("{report}");
        assert_eq!(report["extended"]["fixture"]["trace_rows"], 100_000);
        assert_eq!(report["extended"]["source_query"]["requests"], 30);
        assert_eq!(
            report["extended"]["playback_tick"]["signal_counts"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(report["exit_code"], 0);
    }

    #[test]
    #[ignore = "manual pause snapshot clone benchmark"]
    fn benchmark_frame_log_pause_snapshot_clone_at_capacity() {
        let mut log = crate::data::session_runtime::FrameLog::default();
        for index in 0..200_000 {
            log.append_test_row(FrameRow {
                frame: canscope_core::TraceRecord::Can(CanFrame {
                    timestamp: index as f64 / 1000.0,
                    bus_id: 0,
                    can_id: 0x100,
                    is_extended: false,
                    is_remote: false,
                    is_fd: false,
                    is_brs: false,
                    is_error: false,
                    is_tx: false,
                    dlc: 8,
                    data: [0xAA; 64],
                }),
                message_name: Some("EngineStatus".into()),
                time_origin: 0.0,
                start_time: Some("2025-12-31T13:15:30".into()),
                previous_timestamp: None,
            });
        }

        let mut samples_ms = Vec::with_capacity(30);
        for _ in 0..30 {
            let started = Instant::now();
            let snapshot = std::hint::black_box(log.clone());
            samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(snapshot);
        }
        samples_ms.sort_by(f64::total_cmp);
        let p95 = samples_ms[(samples_ms.len() * 95).div_ceil(100) - 1];
        let row_storage_mb =
            std::mem::size_of::<(u64, FrameRow)>() as f64 * 200_000.0 / (1024.0 * 1024.0);
        println!(
            "FrameLog shallow pause snapshot clone at 200k rows: p95={p95:.3}ms, inline row storage={row_storage_mb:.1}MiB (excluding String allocations)"
        );
        assert!(
            p95 < 1000.0 / 55.0,
            "FrameLog shallow pause snapshot clone p95 {p95:.3}ms exceeds the 55fps budget"
        );
    }
}
