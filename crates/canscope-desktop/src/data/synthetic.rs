use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use canscope_app_core::ChartSignalRef;
use canscope_chartdata::{ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta};
use parking_lot::RwLock;

pub struct SyntheticRuntime {
    pub store: Arc<RwLock<ChartDataStore>>,
    pub signals: Vec<ChartSignalRef>,
    latest_timestamp: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SyntheticRuntime {
    pub fn start_with_context(
        series_count: usize,
        rate_hz: f64,
        history_seconds: f64,
        repaint_context: egui::Context,
    ) -> Self {
        Self::start_inner(
            series_count,
            rate_hz,
            history_seconds,
            Some(repaint_context),
        )
    }

    fn start_inner(
        series_count: usize,
        rate_hz: f64,
        history_seconds: f64,
        repaint_context: Option<egui::Context>,
    ) -> Self {
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            512 * 1024 * 1024,
        ))));
        let mut signals = Vec::new();
        for index in 0..series_count {
            let key = SeriesKey {
                bus_id: 0,
                can_id: index as u32 + 1,
                is_extended: false,
                signal_name: format!("合成信号 {}", index + 1).into_boxed_str(),
            };
            let meta = SeriesMeta {
                unit: "V".into(),
                physical_min: Some(-5.0),
                physical_max: Some(5.0),
                precision: Precision::F32,
            };
            store.write().register(key.clone(), meta).unwrap();
            signals.push(ChartSignalRef {
                key,
                name: format!("合成信号 {}", index + 1),
                unit: "V".to_string(),
                color: signal_color(index),
            });
        }

        let history_samples = (history_seconds.max(0.0) * rate_hz.max(1.0)).ceil() as usize;
        if history_samples > 0 {
            let interval_secs = 1.0 / rate_hz.max(1.0);
            let batch: Vec<_> = signals
                .iter()
                .enumerate()
                .map(|(index, signal)| {
                    let phase = index as f64 * 0.37;
                    let samples = (0..history_samples)
                        .map(|tick| {
                            let timestamp = tick as f64 * interval_secs;
                            let value = (timestamp * (0.7 + index as f64 * 0.03) + phase).sin()
                                * 3.2
                                + ((tick as f64 * 0.17 + index as f64).sin()) * 0.18;
                            (timestamp, value as f32)
                        })
                        .collect();
                    (signal.key.clone(), samples)
                })
                .collect();
            store.write().append_batch(&batch).unwrap();
        }

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_store = Arc::clone(&store);
        let latest_timestamp = Arc::new(AtomicU64::new(
            (history_samples.saturating_sub(1) as f64 / rate_hz.max(1.0)).to_bits(),
        ));
        let thread_latest_timestamp = Arc::clone(&latest_timestamp);
        let thread_signals = signals.clone();
        let interval = Duration::from_secs_f64(1.0 / rate_hz.max(1.0));
        let thread = thread::spawn(move || {
            let started = Instant::now();
            let mut tick = 0u64;
            while !thread_stop.load(Ordering::Acquire) {
                let elapsed = history_seconds.max(0.0) + started.elapsed().as_secs_f64();
                let mut batch = Vec::with_capacity(thread_signals.len());
                for (index, signal) in thread_signals.iter().enumerate() {
                    let phase = index as f64 * 0.37;
                    let value = (elapsed * (0.7 + index as f64 * 0.03) + phase).sin() * 3.2
                        + ((tick as f64 * 0.17 + index as f64).sin()) * 0.18;
                    batch.push((signal.key.clone(), vec![(elapsed, value as f32)]));
                }
                thread_store.write().append_batch(&batch).unwrap();
                thread_latest_timestamp.store(elapsed.to_bits(), Ordering::Release);
                if let Some(context) = &repaint_context {
                    context.request_repaint();
                }
                tick = tick.saturating_add(1);
                thread::sleep(interval);
            }
        });

        Self {
            store,
            signals,
            latest_timestamp,
            stop,
            thread: Some(thread),
        }
    }

    pub fn latest_timestamp(&self) -> f64 {
        f64::from_bits(self.latest_timestamp.load(Ordering::Acquire))
    }
}

impl Drop for SyntheticRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn signal_color(index: usize) -> [u8; 4] {
    let hue = (index as f64 * 137.508) % 360.0;
    let (r, g, b) = hsv_to_rgb(hue, 0.72, 0.92);
    [r, g, b, 255]
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_registers_requested_signal_count() {
        let runtime = SyntheticRuntime::start_inner(8, 100.0, 0.0, None);
        assert_eq!(runtime.signals.len(), 8);
        assert_eq!(runtime.store.read().session_info().series_count, 8);
    }

    #[test]
    fn signal_colors_are_unique_for_normalized_index_range() {
        let first = signal_color(0);
        let second = signal_color(1);
        assert_ne!(first, second);
    }

    #[test]
    fn synthetic_history_preloads_requested_sample_count() {
        let runtime = SyntheticRuntime::start_inner(2, 10.0, 3.0, None);
        assert!(runtime.store.read().session_info().total_samples >= 60);
        assert!(runtime.latest_timestamp() >= 2.9);
    }

    #[test]
    fn synthetic_batches_request_ui_repaint() {
        let context = egui::Context::default();
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let callback_requests = Arc::clone(&requests);
        context.set_request_repaint_callback(move |_| {
            callback_requests.fetch_add(1, Ordering::Relaxed);
        });

        let runtime = SyntheticRuntime::start_with_context(1, 100.0, 0.0, context);
        let deadline = Instant::now() + Duration::from_secs(1);
        while requests.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }

        drop(runtime);
        assert!(requests.load(Ordering::Relaxed) > 0);
    }
}
