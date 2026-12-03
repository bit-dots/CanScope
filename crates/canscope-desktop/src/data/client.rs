use std::sync::Arc;
use std::time::Instant;

use canscope_app_core::{ChartSignalRef, ChartViewState};
use canscope_chartdata::{
    ChartDataStore, Direction, PinToken, QueryError, Sample, SeriesKey, SeriesWindow, WindowData,
    WindowRequest,
};
use parking_lot::RwLock;

use crate::bench::BenchMetrics;
use crate::chart::scene::{ChartScene, LodPoint, SeriesScene};

struct QueryKey {
    data_version: u64,
    max_points: u32,
    visible_keys: Vec<SeriesKey>,
    range_secs: (f64, f64),
}

struct PinnedRange {
    token: PinToken,
    series: Vec<SeriesKey>,
    range_secs: (f64, f64),
}

pub struct ChartDataClient {
    store: Arc<RwLock<ChartDataStore>>,
    signals: Vec<ChartSignalRef>,
    output: WindowData,
    query_key: Option<QueryKey>,
    scene: Option<Arc<ChartScene>>,
    next_revision: u64,
    layout_revision: u64,
    pinned_range: Option<PinnedRange>,
    metrics: Option<Arc<BenchMetrics>>,
}

impl ChartDataClient {
    pub fn new(
        store: Arc<RwLock<ChartDataStore>>,
        signals: Vec<ChartSignalRef>,
        metrics: Option<Arc<BenchMetrics>>,
    ) -> Self {
        Self {
            store,
            signals,
            output: WindowData::default(),
            query_key: None,
            scene: None,
            next_revision: 0,
            layout_revision: 0,
            pinned_range: None,
            metrics,
        }
    }

    pub fn update(
        &mut self,
        view: &ChartViewState,
        plot_size: (f32, f32),
        visible_keys: &[SeriesKey],
        latest: f64,
    ) -> Result<Arc<ChartScene>, QueryError> {
        let visible_keys = visible_keys.to_vec();
        let range_secs = view.x_range(latest);
        let max_points = ((plot_size.0 * 2.0).clamp(500.0, 4000.0)) as u32;
        let data_version = self.store.read().data_version();
        let cache_matches = self.query_key.as_ref().is_some_and(|key| {
            key.data_version == data_version
                && key.max_points == max_points
                && key.visible_keys == visible_keys
                && key.range_secs == range_secs
        });
        let width_changed = self
            .scene
            .as_ref()
            .is_some_and(|scene| scene.plot_size.0 != plot_size.0);
        if width_changed {
            self.layout_revision = self.layout_revision.saturating_add(1);
        }

        if cache_matches {
            let size_changed = self
                .scene
                .as_ref()
                .is_some_and(|scene| scene.plot_size != plot_size);
            let current_scene = self.scene.as_ref().expect("query cache has a scene");
            let y_range = effective_y_range(view, &visible_keys, current_scene.auto_y_range);
            let y_changed = current_scene.y_range != y_range;
            if size_changed || y_changed {
                let scene = self.scene.as_mut().expect("query cache has a scene");
                let scene = Arc::make_mut(scene);
                if size_changed {
                    scene.plot_size = plot_size;
                    scene.layout_revision = self.layout_revision;
                }
                if y_changed {
                    scene.y_range = y_range;
                    self.next_revision = self.next_revision.saturating_add(1);
                    scene.revision = self.next_revision;
                }
            }
            return Ok(Arc::clone(
                self.scene.as_ref().expect("query cache has a scene"),
            ));
        }

        let (t0, t1) = range_secs;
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
        let mut signals = Vec::new();
        {
            let store = self.store.read();
            let query_started = Instant::now();
            store.query_window(&request, &mut self.output)?;
            if let Some(metrics) = &self.metrics {
                metrics.record_query(query_started.elapsed());
            }
            for (index, window) in self.output.series.iter().enumerate() {
                let Some(signal) = visible_keys
                    .get(index)
                    .and_then(|key| self.signals.iter().find(|signal| signal.key == *key))
                else {
                    continue;
                };
                signals.push(signal.clone());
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

        let auto_y_range = (y_min, y_max);
        let y_range = effective_y_range(view, &visible_keys, auto_y_range);
        self.next_revision = self.next_revision.saturating_add(1);
        let scene = Arc::new(ChartScene {
            x_range: (t0 * 1000.0, t1 * 1000.0),
            y_range,
            auto_y_range,
            plot_size,
            series: series_scenes,
            signals,
            revision: self.next_revision,
            layout_revision: self.layout_revision,
        });
        self.query_key = Some(QueryKey {
            data_version,
            max_points,
            visible_keys,
            range_secs,
        });
        self.scene = Some(Arc::clone(&scene));
        Ok(scene)
    }

    pub fn session_info(&self) -> canscope_chartdata::SessionInfo {
        self.store.read().session_info()
    }

    pub fn read_at(&self, key: &SeriesKey, time_secs: f64) -> Option<Sample> {
        self.store
            .read()
            .value_at(key, time_secs, Direction::Nearest)
    }

    pub fn sync_pause_pin(
        &mut self,
        view: &ChartViewState,
        visible_keys: &[SeriesKey],
        latest: f64,
    ) {
        if !view.paused || visible_keys.is_empty() {
            self.release_pin();
            return;
        }

        let range_secs = view.x_range(latest);
        if self
            .pinned_range
            .as_ref()
            .is_some_and(|pin| pin.series == visible_keys && pin.range_secs == range_secs)
        {
            return;
        }

        self.release_pin();
        let token = self
            .store
            .read()
            .pin_range(visible_keys, range_secs.0, range_secs.1);
        self.pinned_range = Some(PinnedRange {
            token,
            series: visible_keys.to_vec(),
            range_secs,
        });
    }

    pub fn release_pin(&mut self) {
        if let Some(pin) = self.pinned_range.take() {
            self.store.read().release_pin(pin.token);
        }
    }

    pub fn bench_metrics(&self) -> Option<Arc<BenchMetrics>> {
        self.metrics.as_ref().map(Arc::clone)
    }
}

impl Drop for ChartDataClient {
    fn drop(&mut self) {
        self.release_pin();
    }
}

fn effective_y_range(
    view: &ChartViewState,
    visible_keys: &[SeriesKey],
    auto_range: (f64, f64),
) -> (f64, f64) {
    visible_keys
        .first()
        .and_then(|key| view.y.0.get(key).copied())
        .unwrap_or(auto_range)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{BenchConfig, BenchMetrics};
    use canscope_app_core::XView;
    use canscope_chartdata::{MemoryBudget, Precision, SeriesMeta};
    use std::time::Duration;

    fn client() -> (ChartDataClient, SeriesKey) {
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            1024 * 1024,
        ))));
        let key = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "test".into(),
        };
        store
            .write()
            .register(
                key.clone(),
                SeriesMeta {
                    unit: "V".into(),
                    physical_min: None,
                    physical_max: None,
                    precision: Precision::F32,
                },
            )
            .unwrap();
        store
            .write()
            .append_batch(&[(key.clone(), vec![(1.0, 2.0f32)])])
            .unwrap();
        let signals = vec![ChartSignalRef {
            key: key.clone(),
            name: "test".to_string(),
            unit: "V".to_string(),
            color: [255, 0, 0, 255],
        }];
        (ChartDataClient::new(store, signals, None), key)
    }

    #[test]
    fn unchanged_data_and_query_view_reuse_scene() {
        let (mut client, key) = client();
        let view = ChartViewState::default();
        let first = client
            .update(&view, (400.0, 200.0), &[key.clone()], 1.0)
            .unwrap();
        let second = client.update(&view, (400.0, 200.0), &[key], 1.0).unwrap();

        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.revision, second.revision);
    }

    #[test]
    fn plot_resize_updates_scene_without_changing_query_data() {
        let (mut client, key) = client();
        let metrics = BenchMetrics::shared();
        client.metrics = Some(Arc::clone(&metrics));
        let view = ChartViewState::default();
        let first = client
            .update(&view, (200.0, 200.0), &[key.clone()], 1.0)
            .unwrap();
        let first_revision = first.revision;
        let resized = client.update(&view, (201.0, 240.0), &[key], 1.0).unwrap();

        assert_eq!(resized.plot_size, (201.0, 240.0));
        assert_eq!(resized.revision, first_revision);
        assert!(resized.layout_revision > first.layout_revision);
        let config = BenchConfig {
            series_count: 1,
            rate_hz: 100.0,
            duration: Some(Duration::from_secs(1)),
            frame_limit: 300,
        };
        assert_eq!(metrics.report(2, config)["query"]["count"], 1);
    }

    #[test]
    fn height_only_resize_does_not_change_gpu_layout_revision() {
        let (mut client, key) = client();
        let view = ChartViewState::default();
        let first = client
            .update(&view, (200.0, 200.0), &[key.clone()], 1.0)
            .unwrap();
        let resized = client.update(&view, (200.0, 240.0), &[key], 1.0).unwrap();

        assert_eq!(resized.revision, first.revision);
        assert_eq!(resized.layout_revision, first.layout_revision);
    }

    #[test]
    fn new_data_invalidates_cached_scene() {
        let (mut client, key) = client();
        let view = ChartViewState::default();
        let first = client
            .update(&view, (400.0, 200.0), &[key.clone()], 1.0)
            .unwrap();
        let first_revision = first.revision;

        client
            .store
            .write()
            .append_batch(&[(key.clone(), vec![(2.0, 3.0f32)])])
            .unwrap();
        let updated = client.update(&view, (400.0, 200.0), &[key], 2.0).unwrap();

        assert!(updated.revision > first_revision);
        assert_eq!(updated.series[0].raw[0].len(), 2);
    }

    #[test]
    fn manual_view_queries_the_requested_time_window() {
        let (mut client, key) = client();
        let mut view = ChartViewState::default();
        view.x = XView::Manual { lo: 0.5, hi: 1.5 };

        let scene = client.update(&view, (400.0, 200.0), &[key], 10.0).unwrap();

        assert_eq!(scene.x_range, (500.0, 1500.0));
    }

    #[test]
    fn x_range_change_requeries_and_y_override_reuses_data() {
        let (mut client, key) = client();
        let metrics = BenchMetrics::shared();
        client.metrics = Some(Arc::clone(&metrics));
        let view = ChartViewState::default();
        let first = client
            .update(&view, (400.0, 200.0), &[key.clone()], 1.0)
            .unwrap();

        let mut manual_view = view.clone();
        manual_view.x = XView::Manual { lo: 0.5, hi: 1.5 };
        let x_changed = client
            .update(&manual_view, (400.0, 200.0), &[key.clone()], 10.0)
            .unwrap();
        assert_ne!(x_changed.x_range, first.x_range);

        manual_view.y.0.insert(key.clone(), (-10.0, 10.0));
        let y_changed = client
            .update(&manual_view, (400.0, 200.0), &[key.clone()], 10.0)
            .unwrap();
        assert_eq!(y_changed.y_range, (-10.0, 10.0));
        assert!(y_changed.revision > x_changed.revision);

        let config = BenchConfig {
            series_count: 1,
            rate_hz: 100.0,
            duration: Some(Duration::from_secs(1)),
            frame_limit: 300,
        };
        assert_eq!(metrics.report(3, config)["query"]["count"], 2);
    }

    #[test]
    fn paused_view_pins_visible_range_and_resume_releases_it() {
        let (mut client, key) = client();
        let mut view = ChartViewState::default();
        view.x = XView::Manual { lo: 0.0, hi: 1.0 };
        view.paused = true;
        let visible = [key.clone()];

        client.sync_pause_pin(&view, &visible, 1.0);
        let first_token = client.pinned_range.as_ref().unwrap().token;
        client.sync_pause_pin(&view, &visible, 1.0);
        assert_eq!(client.pinned_range.as_ref().unwrap().token, first_token);

        view.paused = false;
        client.sync_pause_pin(&view, &visible, 1.0);
        assert!(client.pinned_range.is_none());
    }
}
