use std::sync::Arc;

use canscope_app_core::ChartSignalRef;
use canscope_chartdata::{
    ChartDataStore, Direction, SeriesKey, SeriesWindow, WindowData, WindowRequest,
};
use parking_lot::RwLock;

use crate::chart::scene::{ChartScene, LodPoint, SeriesScene};

pub struct ChartDataClient {
    store: Arc<RwLock<ChartDataStore>>,
    signals: Vec<ChartSignalRef>,
    output: WindowData,
    last_data_version: u64,
}

impl ChartDataClient {
    pub fn new(store: Arc<RwLock<ChartDataStore>>, signals: Vec<ChartSignalRef>) -> Self {
        Self {
            store,
            signals,
            output: WindowData::default(),
            last_data_version: u64::MAX,
        }
    }

    pub fn update(&mut self, plot_width_px: u32, visible_keys: &[SeriesKey]) -> ChartScene {
        let visible_keys = visible_keys.to_vec();
        let visible_refs: Vec<_> = self
            .signals
            .iter()
            .filter(|signal| visible_keys.contains(&signal.key))
            .cloned()
            .collect();

        let (latest, data_version) = {
            let store = self.store.read();
            let mut latest = 0.0f64;
            for key in &visible_keys {
                if let Some(sample) = store.value_at(key, f64::MAX, Direction::Before) {
                    latest = latest.max(sample.timestamp);
                }
            }
            (latest, store.data_version())
        };

        let t1 = latest;
        let t0 = (latest - 60.0).max(0.0);
        let max_points = ((plot_width_px as f32 * 2.0).clamp(500.0, 4000.0)) as u32;
        let request = WindowRequest {
            series: &visible_keys,
            t0,
            t1,
            max_points_per_series: max_points,
            level: None,
        };

        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        let mut series_scenes = Vec::new();
        {
            let store = self.store.read();
            if store.query_window(&request, &mut self.output).is_ok() {
                for (index, window) in self.output.series.iter().enumerate() {
                    let signal = visible_refs.get(index).cloned();
                    let Some(signal) = signal else {
                        continue;
                    };
                    let mut lod = Vec::new();
                    let mut raw = Vec::new();
                    match window {
                        SeriesWindow::Raw { ts_ms, values } => {
                            let points: Vec<_> = ts_ms
                                .iter()
                                .copied()
                                .zip(values.iter().copied())
                                .map(|(x_ms, value)| {
                                    y_min = y_min.min(value);
                                    y_max = y_max.max(value);
                                    (t0 * 1000.0 + f64::from(x_ms), value)
                                })
                                .collect();
                            raw.push(points);
                        }
                        SeriesWindow::Lod { buckets } => {
                            for bucket in buckets {
                                y_min = y_min.min(f64::from(bucket.min));
                                y_max = y_max.max(f64::from(bucket.max));
                                lod.push(LodPoint {
                                    x_ms: t0 * 1000.0 + f64::from(bucket.start_ms),
                                    min: f64::from(bucket.min),
                                    max: f64::from(bucket.max),
                                });
                            }
                        }
                        SeriesWindow::Empty => {}
                    }
                    series_scenes.push(SeriesScene {
                        color: signal.color,
                        lod,
                        raw,
                    });
                }
            }
        }

        if y_min.is_infinite() || y_max.is_infinite() {
            y_min = -5.0;
            y_max = 5.0;
        } else if (y_max - y_min).abs() < f64::EPSILON {
            let center = (y_max + y_min) * 0.5;
            y_min = center - 1.0;
            y_max = center + 1.0;
        } else {
            let margin = (y_max - y_min) * 0.08;
            y_min -= margin;
            y_max += margin;
        }

        let revision = if data_version == self.last_data_version {
            data_version
        } else {
            self.last_data_version = data_version;
            data_version
        };

        ChartScene {
            base_ts: t0,
            x_range: (t0 * 1000.0, t1 * 1000.0),
            y_range: (y_min, y_max),
            plot_size: (plot_width_px as f32, 1.0),
            series: series_scenes,
            signals: visible_refs,
            revision,
        }
    }

    pub fn session_info(&self) -> canscope_chartdata::SessionInfo {
        self.store.read().session_info()
    }
}
