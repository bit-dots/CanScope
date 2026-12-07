use std::sync::Arc;
use std::time::Instant;

use canscope_app_core::{ChartSignalRef, ChartViewState, LaneMode};
use canscope_chartdata::{
    ChartDataStore, Direction, PinToken, QueryError, Sample, SeriesKey, SeriesWindow, WindowData,
    WindowRequest,
};
use parking_lot::RwLock;

use crate::bench::BenchMetrics;
use crate::chart::layout::LaneLayout;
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

struct SeriesSceneData {
    auto_y_range: (f64, f64),
    lod: Arc<[LodPoint]>,
    raw: Arc<[Vec<(f64, f64)>]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SignalSummary {
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(PartialEq)]
struct SceneKey {
    view_revision: u64,
    lane_mode: LaneMode,
    primary_signal: Option<SeriesKey>,
    layout_revision: u64,
}

pub struct ChartDataClient {
    store: Arc<RwLock<ChartDataStore>>,
    signals: Vec<ChartSignalRef>,
    output: WindowData,
    query_key: Option<QueryKey>,
    query_series: Vec<SeriesScene>,
    scene: Option<Arc<ChartScene>>,
    scene_key: Option<SceneKey>,
    last_layout: Option<LaneLayout>,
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
            query_series: Vec::new(),
            scene: None,
            scene_key: None,
            last_layout: None,
            next_revision: 0,
            layout_revision: 0,
            pinned_range: None,
            metrics,
        }
    }

    pub fn set_signals(&mut self, signals: Vec<ChartSignalRef>) {
        if self.signals != signals {
            self.signals = signals;
            self.query_key = None;
            self.query_series.clear();
            self.scene = None;
            self.scene_key = None;
        }
    }

    pub fn update(
        &mut self,
        view: &ChartViewState,
        plot_size: (f32, f32),
        visible_keys: &[SeriesKey],
        latest: f64,
        layout: &LaneLayout,
    ) -> Result<Arc<ChartScene>, QueryError> {
        let visible_keys = visible_keys.to_vec();
        let range_secs = view.x_range(latest);
        let max_points = ((plot_size.0 * 2.0).clamp(500.0, 4000.0)) as u32;
        let data_version = self.store.read().data_version();
        let query_cache_matches = self.query_key.as_ref().is_some_and(|key| {
            key.data_version == data_version
                && key.max_points == max_points
                && key.visible_keys == visible_keys
                && key.range_secs == range_secs
        });
        let layout_changed = self
            .last_layout
            .as_ref()
            .is_none_or(|previous| layout_requires_upload(previous, layout, view.lanes));
        if layout_changed {
            self.layout_revision = self.layout_revision.saturating_add(1);
        }
        self.last_layout = Some(layout.clone());

        if !query_cache_matches {
            let (t0, t1) = range_secs;
            let request = WindowRequest {
                series: &visible_keys,
                t0,
                t1,
                max_points_per_series: max_points,
                level: None,
            };
            let mut query_series = Vec::new();
            {
                let store = self.store.read();
                let query_started = Instant::now();
                store.query_window(&request, &mut self.output)?;
                if let Some(metrics) = &self.metrics {
                    metrics.record_query(query_started.elapsed());
                }
                for (index, window) in self.output.series.iter().enumerate() {
                    let Some(key) = visible_keys.get(index) else {
                        continue;
                    };
                    let Some(signal) = self.signals.iter().find(|signal| signal.key == *key) else {
                        continue;
                    };
                    let data = series_scene_data(window, t0);
                    query_series.push(SeriesScene {
                        key: key.clone(),
                        color: signal.color,
                        auto_y_range: data.auto_y_range,
                        y_range: data.auto_y_range,
                        lod: data.lod,
                        raw: data.raw,
                    });
                }
            }
            self.query_series = query_series;
            self.query_key = Some(QueryKey {
                data_version,
                max_points,
                visible_keys: visible_keys.clone(),
                range_secs,
            });
        }

        let scene_mapping_changed = !query_cache_matches
            || self.scene_key.as_ref().is_none_or(|previous| {
                previous.view_revision != view.revision
                    || previous.lane_mode != view.lanes
                    || previous.primary_signal != view.primary_signal
            });
        let scene_key = SceneKey {
            view_revision: view.revision,
            lane_mode: view.lanes,
            primary_signal: view.primary_signal.clone(),
            layout_revision: self.layout_revision,
        };
        if query_cache_matches
            && !layout_changed
            && self.scene_key.as_ref() == Some(&scene_key)
            && let Some(scene) = &self.scene
        {
            if scene.plot_size != plot_size {
                Arc::make_mut(self.scene.as_mut().unwrap()).plot_size = plot_size;
            }
            return Ok(Arc::clone(self.scene.as_ref().unwrap()));
        }

        let lanes = build_lanes(
            view,
            &visible_keys,
            &self.query_series,
            self.scene.as_deref(),
        );
        if scene_mapping_changed {
            self.next_revision = self.next_revision.saturating_add(1);
        }
        let scene = Arc::new(ChartScene {
            x_range: (range_secs.0 * 1000.0, range_secs.1 * 1000.0),
            plot_size,
            lanes,
            revision: self.next_revision,
            layout_revision: self.layout_revision,
        });
        self.scene_key = Some(scene_key);
        self.scene = Some(Arc::clone(&scene));
        Ok(scene)
    }

    pub fn session_info(&self) -> canscope_chartdata::SessionInfo {
        self.store.read().session_info()
    }

    pub fn sample_count(&self, keys: &[SeriesKey]) -> u64 {
        self.store.read().sample_count(keys)
    }

    pub fn read_at(&self, key: &SeriesKey, time_secs: f64) -> Option<Sample> {
        self.store
            .read()
            .value_at(key, time_secs, Direction::Nearest)
    }

    pub fn signal_summaries(
        &self,
        keys: &[SeriesKey],
        t0: f64,
        t1: f64,
        value_time: f64,
    ) -> Result<Vec<SignalSummary>, QueryError> {
        let request = WindowRequest {
            series: keys,
            t0,
            t1,
            max_points_per_series: 2048,
            level: None,
        };
        let store = self.store.read();
        let mut output = WindowData::default();
        store.query_window(&request, &mut output)?;
        Ok(keys
            .iter()
            .zip(output.series.iter())
            .map(|(key, window)| {
                let (min, max) = match window {
                    SeriesWindow::Raw { values, .. } => finite_min_max(values.iter().copied()),
                    SeriesWindow::Lod { buckets } => finite_min_max(
                        buckets
                            .iter()
                            .flat_map(|bucket| [f64::from(bucket.min), f64::from(bucket.max)]),
                    ),
                    SeriesWindow::Empty => (None, None),
                };
                SignalSummary {
                    value: store
                        .value_at(key, value_time, Direction::Before)
                        .map(|sample| sample.value),
                    min,
                    max,
                }
            })
            .collect())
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

fn finite_min_max(values: impl Iterator<Item = f64>) -> (Option<f64>, Option<f64>) {
    values
        .filter(|value| value.is_finite())
        .fold((None, None), |(min, max), value| {
            (
                Some(min.map_or(value, |current: f64| current.min(value))),
                Some(max.map_or(value, |current: f64| current.max(value))),
            )
        })
}

impl Drop for ChartDataClient {
    fn drop(&mut self) {
        self.release_pin();
    }
}

fn layout_requires_upload(previous: &LaneLayout, next: &LaneLayout, mode: LaneMode) -> bool {
    if previous.plot.2 != next.plot.2 {
        return true;
    }
    if mode == LaneMode::Overlay {
        return false;
    }
    previous.plot.3 != next.plot.3
        || previous.lanes.len() != next.lanes.len()
        || previous
            .lanes
            .iter()
            .zip(&next.lanes)
            .any(|(before, after)| {
                before.key != after.key
                    || before.y - previous.plot.1 != after.y - next.plot.1
                    || before.h != after.h
            })
}

fn series_scene_data(window: &SeriesWindow, t0: f64) -> SeriesSceneData {
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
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

    let auto_y_range = if y_min.is_infinite() || y_max.is_infinite() {
        (-5.0, 5.0)
    } else if (y_max - y_min).abs() < f64::EPSILON {
        let center = (y_max + y_min) * 0.5;
        (center - 1.0, center + 1.0)
    } else {
        let margin = (y_max - y_min) * 0.08;
        (y_min - margin, y_max + margin)
    };
    SeriesSceneData {
        auto_y_range,
        lod: lod.into(),
        raw: raw.into(),
    }
}

fn build_lanes(
    view: &ChartViewState,
    visible_keys: &[SeriesKey],
    query_series: &[SeriesScene],
    previous_scene: Option<&ChartScene>,
) -> Vec<crate::chart::scene::LaneScene> {
    let mut series: Vec<_> = query_series
        .iter()
        .cloned()
        .map(|mut series| {
            series.y_range = view
                .y
                .0
                .get(&series.key)
                .copied()
                .or_else(|| {
                    (!view.y_auto_fit)
                        .then(|| {
                            previous_scene
                                .and_then(|scene| {
                                    scene
                                        .lanes
                                        .iter()
                                        .flat_map(|lane| &lane.series)
                                        .find(|previous| previous.key == series.key)
                                })
                                .map(|previous| previous.y_range)
                        })
                        .flatten()
                })
                .unwrap_or(series.auto_y_range);
            series
        })
        .collect();

    match view.lanes {
        LaneMode::Overlay => {
            let primary = view
                .primary_signal
                .as_ref()
                .filter(|key| visible_keys.contains(key))
                .or_else(|| visible_keys.first())
                .cloned();
            let Some(primary) = primary else {
                return Vec::new();
            };
            let Some(primary_series) = series.iter().find(|series| series.key == primary) else {
                return Vec::new();
            };
            vec![crate::chart::scene::LaneScene {
                key: primary,
                y_range: primary_series.y_range,
                series,
            }]
        }
        LaneMode::Split => series
            .drain(..)
            .map(|series| crate::chart::scene::LaneScene {
                key: series.key.clone(),
                y_range: series.y_range,
                series: vec![series],
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{BenchConfig, BenchMetrics};
    use canscope_app_core::XView;
    use canscope_chartdata::{MemoryBudget, Precision, SeriesMeta};
    use std::time::Duration;

    fn update(
        client: &mut ChartDataClient,
        view: &ChartViewState,
        plot_size: (f32, f32),
        keys: &[SeriesKey],
        latest: f64,
    ) -> Result<Arc<ChartScene>, QueryError> {
        let layout = crate::chart::layout::compute_lanes(
            (
                0.0,
                0.0,
                plot_size.0 + crate::chart::layout::Y_AXIS_WIDTH,
                plot_size.1,
            ),
            keys,
            view.lanes,
            0.0,
        );
        client.update(view, plot_size, keys, latest, &layout)
    }

    fn client_with_count(count: usize) -> (ChartDataClient, Vec<SeriesKey>) {
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            1024 * 1024,
        ))));
        let mut keys = Vec::new();
        let mut signals = Vec::new();
        let mut batches = Vec::new();
        for index in 0..count {
            let key = SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: format!("signal-{index}").into(),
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
            keys.push(key.clone());
            signals.push(ChartSignalRef {
                key: key.clone(),
                name: key.signal_name.to_string(),
                unit: "V".to_string(),
                color: [255, 0, 0, 255],
            });
            batches.push((key, vec![(1.0, index as f32 + 2.0)]));
        }
        store.write().append_batch(&batches).unwrap();
        (ChartDataClient::new(store, signals, None), keys)
    }

    fn client() -> (ChartDataClient, SeriesKey) {
        let (client, mut keys) = client_with_count(1);
        (client, keys.pop().unwrap())
    }

    #[test]
    fn sample_count_sums_only_requested_series() {
        let (client, keys) = client_with_count(2);

        assert_eq!(client.sample_count(&keys[..1]), 1);
        assert_eq!(client.sample_count(&keys), 2);
        assert_eq!(client.sample_count(&[]), 0);
    }

    #[test]
    fn disabled_y_auto_fit_keeps_the_previous_visible_range() {
        let (_, key) = client();
        let series = SeriesScene {
            key: key.clone(),
            color: [255, 0, 0, 255],
            auto_y_range: (0.0, 10.0),
            y_range: (0.0, 10.0),
            lod: Vec::new().into(),
            raw: Vec::new().into(),
        };
        let previous_scene = ChartScene {
            x_range: (0.0, 1000.0),
            plot_size: (400.0, 200.0),
            lanes: vec![crate::chart::scene::LaneScene {
                key: key.clone(),
                y_range: (-2.0, 4.0),
                series: vec![SeriesScene {
                    y_range: (-2.0, 4.0),
                    ..series.clone()
                }],
            }],
            revision: 1,
            layout_revision: 1,
        };

        let mut view = ChartViewState::default();
        view.y_auto_fit = false;
        let lanes = build_lanes(
            &view,
            &[key.clone()],
            &[series.clone()],
            Some(&previous_scene),
        );
        assert_eq!(lanes[0].y_range, (-2.0, 4.0));

        view.y_auto_fit = true;
        let lanes = build_lanes(&view, &[key], &[series], Some(&previous_scene));
        assert_eq!(lanes[0].y_range, (0.0, 10.0));
    }

    #[test]
    fn signal_summaries_report_window_bounds_and_cursor_value() {
        let (client, key) = client();

        let summaries = client.signal_summaries(&[key], 0.0, 1.0, 1.0).unwrap();

        assert_eq!(
            summaries,
            vec![SignalSummary {
                value: Some(2.0),
                min: Some(2.0),
                max: Some(2.0),
            }]
        );
    }

    #[test]
    fn unchanged_data_and_query_view_reuse_scene() {
        let (mut client, key) = client();
        let view = ChartViewState::default();
        let first = update(&mut client, &view, (400.0, 200.0), &[key.clone()], 1.0).unwrap();
        let second = update(&mut client, &view, (400.0, 200.0), &[key], 1.0).unwrap();

        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.revision, second.revision);
    }

    #[test]
    fn plot_resize_updates_scene_without_changing_query_data() {
        let (mut client, key) = client();
        let metrics = BenchMetrics::shared();
        client.metrics = Some(Arc::clone(&metrics));
        let view = ChartViewState::default();
        let first = update(&mut client, &view, (200.0, 200.0), &[key.clone()], 1.0).unwrap();
        let first_revision = first.revision;
        let resized = update(&mut client, &view, (201.0, 240.0), &[key], 1.0).unwrap();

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
        let first = update(&mut client, &view, (200.0, 200.0), &[key.clone()], 1.0).unwrap();
        let resized = update(&mut client, &view, (200.0, 240.0), &[key], 1.0).unwrap();

        assert_eq!(resized.revision, first.revision);
        assert_eq!(resized.layout_revision, first.layout_revision);
    }

    #[test]
    fn new_data_invalidates_cached_scene() {
        let (mut client, key) = client();
        let view = ChartViewState::default();
        let first = update(&mut client, &view, (400.0, 200.0), &[key.clone()], 1.0).unwrap();
        let first_revision = first.revision;

        client
            .store
            .write()
            .append_batch(&[(key.clone(), vec![(2.0, 3.0f32)])])
            .unwrap();
        let updated = update(&mut client, &view, (400.0, 200.0), &[key], 2.0).unwrap();

        assert!(updated.revision > first_revision);
        assert_eq!(updated.lanes[0].series[0].raw[0].len(), 2);
    }

    #[test]
    fn manual_view_queries_the_requested_time_window() {
        let (mut client, key) = client();
        let mut view = ChartViewState::default();
        view.x = XView::Manual { lo: 0.5, hi: 1.5 };

        let scene = update(&mut client, &view, (400.0, 200.0), &[key], 10.0).unwrap();

        assert_eq!(scene.x_range, (500.0, 1500.0));
    }

    #[test]
    fn x_range_change_requeries_and_y_override_reuses_data() {
        let (mut client, key) = client();
        let metrics = BenchMetrics::shared();
        client.metrics = Some(Arc::clone(&metrics));
        let view = ChartViewState::default();
        let first = update(&mut client, &view, (400.0, 200.0), &[key.clone()], 1.0).unwrap();

        let mut manual_view = view.clone();
        manual_view.x = XView::Manual { lo: 0.5, hi: 1.5 };
        let x_changed = update(
            &mut client,
            &manual_view,
            (400.0, 200.0),
            &[key.clone()],
            10.0,
        )
        .unwrap();
        assert_ne!(x_changed.x_range, first.x_range);

        manual_view.y.0.insert(key.clone(), (-10.0, 10.0));
        manual_view.revision += 1;
        let y_changed = update(
            &mut client,
            &manual_view,
            (400.0, 200.0),
            &[key.clone()],
            10.0,
        )
        .unwrap();
        assert_eq!(y_changed.lanes[0].series[0].y_range, (-10.0, 10.0));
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
    fn y_ranges_are_independent_and_lane_mode_changes_reuse_query_data() {
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            1024 * 1024,
        ))));
        let keys = ["small", "large"].map(|name| SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: name.into(),
        });
        for key in &keys {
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
        }
        store
            .write()
            .append_batch(&[
                (keys[0].clone(), vec![(0.0, 1.0f32), (1.0, 3.0f32)]),
                (keys[1].clone(), vec![(0.0, 100.0f32), (1.0, 300.0f32)]),
            ])
            .unwrap();
        let signals = keys
            .iter()
            .map(|key| ChartSignalRef {
                key: key.clone(),
                name: key.signal_name.to_string(),
                unit: "V".into(),
                color: [255, 0, 0, 255],
            })
            .collect();
        let metrics = BenchMetrics::shared();
        let mut client = ChartDataClient::new(store, signals, Some(Arc::clone(&metrics)));
        let mut view = ChartViewState {
            primary_signal: Some(keys[0].clone()),
            ..ChartViewState::default()
        };
        let layout =
            crate::chart::layout::compute_lanes((0.0, 0.0, 456.0, 200.0), &keys, view.lanes, 0.0);
        let overlay = client
            .update(&view, (400.0, 200.0), &keys, 1.0, &layout)
            .unwrap();
        assert_eq!(overlay.lanes.len(), 1);
        let shared_lod = Arc::clone(&overlay.lanes[0].series[0].lod);
        let shared_raw = Arc::clone(&overlay.lanes[0].series[0].raw);
        let small_range = overlay.lanes[0].series[0].y_range;
        let large_range = overlay.lanes[0].series[1].y_range;
        assert!(large_range.1 - large_range.0 > (small_range.1 - small_range.0) * 50.0);

        view.y.0.insert(keys[1].clone(), (-10.0, 10.0));
        view.revision += 1;
        let overridden = client
            .update(&view, (400.0, 200.0), &keys, 1.0, &layout)
            .unwrap();
        assert_eq!(overridden.lanes[0].series[1].y_range, (-10.0, 10.0));
        assert_eq!(overridden.lanes[0].y_range, small_range);
        assert!(Arc::ptr_eq(&shared_lod, &overridden.lanes[0].series[0].lod));
        assert!(Arc::ptr_eq(&shared_raw, &overridden.lanes[0].series[0].raw));

        view.lanes = LaneMode::Split;
        view.revision += 1;
        let split_layout =
            crate::chart::layout::compute_lanes((0.0, 0.0, 456.0, 200.0), &keys, view.lanes, 0.0);
        let split = client
            .update(&view, (400.0, 200.0), &keys, 1.0, &split_layout)
            .unwrap();
        assert_eq!(split.lanes.len(), 2);
        assert!(split.lanes.iter().all(|lane| lane.series.len() == 1));
        assert_eq!(split.lanes[1].y_range, (-10.0, 10.0));
        let config = BenchConfig {
            series_count: 2,
            rate_hz: 100.0,
            duration: Some(Duration::from_secs(1)),
            frame_limit: 300,
        };
        assert_eq!(metrics.report(3, config)["query"]["count"], 1);
    }

    #[test]
    fn split_view_queries_only_visible_lanes_and_tracks_scroll_geometry() {
        let (mut client, keys) = client_with_count(5);
        let metrics = BenchMetrics::shared();
        client.metrics = Some(Arc::clone(&metrics));
        let view = ChartViewState {
            lanes: LaneMode::Split,
            ..ChartViewState::default()
        };
        let first_layout =
            crate::chart::layout::compute_lanes((0.0, 0.0, 456.0, 100.0), &keys, view.lanes, 0.0);
        let query_keys: Vec<_> = first_layout
            .lanes
            .iter()
            .map(|lane| lane.key.clone())
            .collect();
        assert!(query_keys.len() < keys.len());
        let first = client
            .update(&view, (400.0, 100.0), &query_keys, 1.0, &first_layout)
            .unwrap();
        assert_eq!(
            first
                .lanes
                .iter()
                .map(|lane| lane.key.clone())
                .collect::<Vec<_>>(),
            query_keys
        );
        let scrolled_layout = crate::chart::layout::compute_lanes(
            (0.0, 0.0, 456.0, 100.0),
            &keys,
            view.lanes,
            crate::chart::layout::MIN_LANE_HEIGHT + crate::chart::layout::LANE_GAP + 1.0,
        );
        let scrolled_keys: Vec<_> = scrolled_layout
            .lanes
            .iter()
            .map(|lane| lane.key.clone())
            .collect();
        assert_ne!(scrolled_keys, query_keys);
        let scrolled = client
            .update(&view, (400.0, 100.0), &scrolled_keys, 1.0, &scrolled_layout)
            .unwrap();

        assert!(scrolled.revision > first.revision);
        assert!(scrolled.layout_revision > first.layout_revision);
        let config = BenchConfig {
            series_count: 5,
            rate_hz: 100.0,
            duration: Some(Duration::from_secs(1)),
            frame_limit: 300,
        };
        assert_eq!(metrics.report(2, config)["query"]["count"], 2);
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
