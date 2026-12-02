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
    pub fn start(series_count: usize, rate_hz: f64) -> Self {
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

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_store = Arc::clone(&store);
        let latest_timestamp = Arc::new(AtomicU64::new(0.0f64.to_bits()));
        let thread_latest_timestamp = Arc::clone(&latest_timestamp);
        let thread_signals = signals.clone();
        let interval = Duration::from_secs_f64(1.0 / rate_hz.max(1.0));
        let thread = thread::spawn(move || {
            let started = Instant::now();
            let mut tick = 0u64;
            while !thread_stop.load(Ordering::Acquire) {
                let elapsed = started.elapsed().as_secs_f64();
                thread_latest_timestamp.store(elapsed.to_bits(), Ordering::Release);
                let mut batch = Vec::with_capacity(thread_signals.len());
                for (index, signal) in thread_signals.iter().enumerate() {
                    let phase = index as f64 * 0.37;
                    let value = (elapsed * (0.7 + index as f64 * 0.03) + phase).sin() * 3.2
                        + ((tick as f64 * 0.17 + index as f64).sin()) * 0.18;
                    batch.push((signal.key.clone(), vec![(elapsed, value as f32)]));
                }
                thread_store.write().append_batch(&batch).unwrap();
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
        let runtime = SyntheticRuntime::start(8, 100.0);
        assert_eq!(runtime.signals.len(), 8);
        assert_eq!(runtime.store.read().session_info().series_count, 8);
    }

    #[test]
    fn signal_colors_are_unique_for_normalized_index_range() {
        let first = signal_color(0);
        let second = signal_color(1);
        assert_ne!(first, second);
    }
}
