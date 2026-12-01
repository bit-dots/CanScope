use std::collections::{HashMap, VecDeque};

use parking_lot::RwLock;

use crate::budget::{MemoryBudget, PinRecord, PinToken};
use crate::chunk::Chunk;
use crate::error::AppendError;
use crate::key::{SeriesKey, SeriesMeta};
use crate::lod::{LodBucket, LodLevel, MAX_LOD_LEVEL};
use crate::query::{QueryError, WindowData, WindowRequest, validate_window_request};

#[derive(Clone, Debug, PartialEq)]
pub struct SeriesStore {
    pub meta: SeriesMeta,
    pub chunks: VecDeque<Chunk>,
    pub last_ts: Option<f64>,
    pub total_samples: u64,
    pub bytes_raw: u64,
    pub bytes_lod: u64,
    pub pin_count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub series_count: usize,
    pub total_samples: u64,
    pub raw_bytes: u64,
    pub lod_bytes: u64,
    pub archive_bytes: u64,
    pub budget_bytes: u64,
    pub over_budget: bool,
    pub version: u64,
    pub out_of_order_count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Before,
    After,
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub timestamp: f64,
    pub value: f64,
}

#[derive(Default)]
struct StoreInner {
    series: HashMap<SeriesKey, SeriesStore>,
    budget: MemoryBudget,
    pins: Vec<PinRecord>,
    version: u64,
    out_of_order_count: u64,
    next_pin_token: u64,
}

pub struct ChartDataStore {
    inner: RwLock<StoreInner>,
}

impl Default for ChartDataStore {
    fn default() -> Self {
        Self::new(MemoryBudget::default())
    }
}

impl ChartDataStore {
    pub fn new(budget: MemoryBudget) -> Self {
        Self {
            inner: RwLock::new(StoreInner {
                budget,
                ..StoreInner::default()
            }),
        }
    }

    pub fn register(&self, key: SeriesKey, meta: SeriesMeta) -> Result<(), AppendError> {
        let mut inner = self.inner.write();
        if let Some(existing) = inner.series.get(&key) {
            if existing.meta.precision != meta.precision {
                return Err(AppendError::PrecisionMismatch);
            }
            if existing.meta != meta {
                return Err(AppendError::MetaMismatch);
            }
            return Ok(());
        }

        inner.series.insert(
            key,
            SeriesStore {
                meta,
                chunks: VecDeque::new(),
                last_ts: None,
                total_samples: 0,
                bytes_raw: 0,
                bytes_lod: 0,
                pin_count: 0,
            },
        );
        Ok(())
    }

    pub fn append(&self, key: &SeriesKey, samples: &[(f64, f32)]) -> Result<(), AppendError> {
        self.append_batch(std::slice::from_ref(&(key.clone(), samples.to_vec())))
    }

    pub fn append_batch(&self, batch: &[(SeriesKey, Vec<(f64, f32)>)]) -> Result<(), AppendError> {
        let mut inner = self.inner.write();
        for (key, samples) in batch {
            for &(timestamp, value) in samples {
                append_one(&mut inner, key, timestamp, f64::from(value))?;
            }
        }
        inner.evict();
        Ok(())
    }

    pub fn set_budget(&self, bytes: u64) {
        let mut inner = self.inner.write();
        inner.budget = MemoryBudget::with_limit(bytes);
        inner.evict();
    }

    pub fn session_info(&self) -> SessionInfo {
        let inner = self.inner.read();
        let mut raw_bytes: u64 = 0;
        let mut lod_bytes: u64 = 0;
        let mut total_samples: u64 = 0;
        for series in inner.series.values() {
            raw_bytes = raw_bytes.saturating_add(series.bytes_raw);
            lod_bytes = lod_bytes.saturating_add(series.bytes_lod);
            total_samples = total_samples.saturating_add(series.total_samples);
        }
        let budget_bytes = inner.budget.total_limit_bytes;
        let over_budget = raw_bytes.saturating_add(lod_bytes) > budget_bytes;
        SessionInfo {
            series_count: inner.series.len(),
            total_samples,
            raw_bytes,
            lod_bytes,
            archive_bytes: 0,
            budget_bytes,
            over_budget,
            version: inner.version,
            out_of_order_count: inner.out_of_order_count,
        }
    }

    pub fn data_version(&self) -> u64 {
        self.inner.read().version
    }

    pub fn query_window(
        &self,
        request: &WindowRequest<'_>,
        out: &mut WindowData,
    ) -> Result<(), QueryError> {
        validate_window_request(request)?;
        let inner = self.inner.read();

        let level = if let Some(level) = request.level {
            level
        } else {
            select_unified_level(&inner, request)
        };

        out.prepare(request.t0, level, request.series.len());
        for key in request.series {
            let Some(series) = inner.series.get(key) else {
                out.append_empty();
                continue;
            };
            if level == 0 {
                query_raw_series(series, request.t0, request.t1, out);
            } else {
                query_lod_series(series, request.t0, request.t1, level, out);
            }
        }
        Ok(())
    }

    pub fn value_at(
        &self,
        key: &SeriesKey,
        timestamp: f64,
        direction: Direction,
    ) -> Option<Sample> {
        let inner = self.inner.read();
        let series = inner.series.get(key)?;

        let mut candidate: Option<Sample> = None;
        for chunk in &series.chunks {
            for index in 0..chunk.len {
                let sample_timestamp = chunk.timestamp_at(index)?;
                let value = chunk.value_at(index)?;
                let sample = Sample {
                    timestamp: sample_timestamp,
                    value,
                };
                match direction {
                    Direction::Before => {
                        if sample_timestamp <= timestamp
                            && candidate.is_none_or(|earlier| sample_timestamp >= earlier.timestamp)
                        {
                            candidate = Some(sample);
                        }
                    }
                    Direction::After => {
                        if sample_timestamp >= timestamp
                            && candidate.is_none_or(|later| sample_timestamp <= later.timestamp)
                        {
                            candidate = Some(sample);
                        }
                    }
                    Direction::Nearest => {
                        if candidate.is_none_or(|nearest| {
                            let distance = (sample_timestamp - timestamp).abs();
                            let nearest_distance = (nearest.timestamp - timestamp).abs();
                            distance < nearest_distance
                                || ((distance - nearest_distance).abs() <= f64::EPSILON
                                    && sample_timestamp < nearest.timestamp)
                        }) {
                            candidate = Some(sample);
                        }
                    }
                }
            }
        }
        candidate
    }

    pub fn pin_range(&self, series: &[SeriesKey], t0: f64, t1: f64) -> PinToken {
        let mut inner = self.inner.write();
        inner.next_pin_token = inner.next_pin_token.wrapping_add(1);
        let token = PinToken(inner.next_pin_token);
        for key in series {
            if let Some(store) = inner.series.get_mut(key) {
                for chunk in &mut store.chunks {
                    if chunk_overlaps(chunk, t0, t1) {
                        chunk.pin_count = chunk.pin_count.saturating_add(1);
                    }
                }
            }
        }
        inner.pins.push(PinRecord {
            token,
            series: series.to_vec(),
            t0,
            t1,
        });
        token
    }

    pub fn release_pin(&self, token: PinToken) {
        let mut inner = self.inner.write();
        if let Some(index) = inner.pins.iter().position(|pin| pin.token == token) {
            let pin = inner.pins.remove(index);
            for key in &pin.series {
                if let Some(store) = inner.series.get_mut(key) {
                    for chunk in &mut store.chunks {
                        if chunk_overlaps(chunk, pin.t0, pin.t1) {
                            chunk.pin_count = chunk.pin_count.saturating_sub(1);
                        }
                    }
                }
            }
        }
    }
}

fn append_one(
    inner: &mut StoreInner,
    key: &SeriesKey,
    timestamp: f64,
    value: f64,
) -> Result<(), AppendError> {
    if !inner.series.contains_key(key) {
        return Err(AppendError::UnknownSeries);
    }

    let store = inner
        .series
        .get_mut(key)
        .ok_or(AppendError::UnknownSeries)?;
    if let Some(last) = store.last_ts {
        if timestamp < last {
            inner.out_of_order_count = inner.out_of_order_count.saturating_add(1);
            store.version_marker();
            return Err(AppendError::OutOfOrder {
                last,
                got: timestamp,
            });
        }
    }

    let needs_new_chunk =
        store.chunks.is_empty() || store.chunks.back().is_some_and(|chunk| chunk.is_full());
    if needs_new_chunk {
        store
            .chunks
            .push_back(Chunk::new(timestamp, store.meta.precision));
    }

    let chunk = store.chunks.back_mut().ok_or(AppendError::UnknownSeries)?;
    match chunk.append(timestamp, value) {
        Ok(()) => {
            store.last_ts = Some(timestamp);
            store.total_samples = store.total_samples.saturating_add(1);
            refresh_series_bytes(store);
            inner.version = inner.version.saturating_add(1);
            Ok(())
        }
        Err(crate::chunk::ChunkAppendError::OutOfOrder { last, got }) => {
            inner.out_of_order_count = inner.out_of_order_count.saturating_add(1);
            Err(AppendError::OutOfOrder { last, got })
        }
        Err(crate::chunk::ChunkAppendError::ChunkFull) => Err(AppendError::OutOfOrder {
            last: timestamp,
            got: timestamp,
        }),
    }
}

impl SeriesStore {
    fn version_marker(&mut self) {}
}

fn refresh_series_bytes(store: &mut SeriesStore) {
    store.bytes_raw = 0;
    store.bytes_lod = 0;
    for chunk in &store.chunks {
        let raw = match &chunk.raw {
            crate::chunk::RawColumn::F32 { ts_ms, values } => {
                ts_ms.capacity() * std::mem::size_of::<f32>()
                    + values.capacity() * std::mem::size_of::<f32>()
            }
            crate::chunk::RawColumn::F64 { ts_ms, values } => {
                ts_ms.capacity() * std::mem::size_of::<f64>()
                    + values.capacity() * std::mem::size_of::<f64>()
            }
        };
        let lod = chunk
            .lod
            .iter()
            .map(|level| level.buckets.capacity() * std::mem::size_of::<LodBucket>())
            .sum::<usize>();
        store.bytes_raw = store.bytes_raw.saturating_add(raw as u64);
        store.bytes_lod = store.bytes_lod.saturating_add(lod as u64);
    }
}

impl StoreInner {
    fn evict(&mut self) {
        loop {
            let total = self
                .series
                .values()
                .map(|series| series.bytes_raw.saturating_add(series.bytes_lod))
                .fold(0u64, u64::saturating_add);
            if total <= self.budget.total_limit_bytes {
                break;
            }

            let oldest = self
                .series
                .iter()
                .filter_map(|(key, series)| {
                    series
                        .chunks
                        .front()
                        .filter(|chunk| chunk.pin_count == 0)
                        .map(|chunk| (chunk.base_ts, key.clone()))
                })
                .min_by(|left, right| left.0.total_cmp(&right.0));

            let Some((_, key)) = oldest else {
                break;
            };
            if let Some(series) = self.series.get_mut(&key) {
                if let Some(chunk) = series.chunks.pop_front() {
                    series.total_samples = series.total_samples.saturating_sub(chunk.len as u64);
                }
                refresh_series_bytes(series);
                if series.chunks.is_empty() {
                    series.last_ts = None;
                }
                self.version = self.version.saturating_add(1);
            }
        }
    }
}

fn chunk_overlaps(chunk: &Chunk, t0: f64, t1: f64) -> bool {
    let chunk_start = chunk.first_timestamp().unwrap_or(chunk.base_ts);
    let chunk_end = chunk.last_timestamp().unwrap_or(chunk.base_ts);
    chunk_start <= t1 && chunk_end >= t0
}

fn select_unified_level(inner: &StoreInner, request: &WindowRequest<'_>) -> u8 {
    let mut counts = vec![0usize; (MAX_LOD_LEVEL + 1) as usize];
    counts[0] = 0;

    for key in request.series {
        let Some(series) = inner.series.get(key) else {
            continue;
        };
        let mut raw_count = 0;
        for chunk in &series.chunks {
            for index in 0..chunk.len {
                if let Some(timestamp) = chunk.timestamp_at(index) {
                    if timestamp >= request.t0 && timestamp <= request.t1 {
                        raw_count += 1;
                    }
                }
            }
            for level in 1..=MAX_LOD_LEVEL as usize {
                let lod = &chunk.lod[level - 1];
                counts[level] += count_visible_buckets(chunk, lod, request.t0, request.t1);
            }
        }
        counts[0] += raw_count;
    }

    crate::lod::select_lod_level(&counts, request.max_points_per_series)
}

fn count_visible_buckets(chunk: &Chunk, lod: &LodLevel, t0: f64, t1: f64) -> usize {
    lod.buckets
        .iter()
        .enumerate()
        .filter(|(index, bucket)| {
            let start = chunk.base_ts + f64::from(bucket.start_ms) / 1000.0;
            let end = lod
                .buckets
                .get(index + 1)
                .map(|next| chunk.base_ts + f64::from(next.start_ms) / 1000.0)
                .unwrap_or_else(|| chunk.last_timestamp().unwrap_or(chunk.base_ts));
            start <= t1 && end >= t0
        })
        .count()
}

fn query_raw_series(series: &SeriesStore, t0: f64, t1: f64, out: &mut WindowData) {
    let mut ts_ms = Vec::new();
    let mut values = Vec::new();
    for chunk in &series.chunks {
        for index in 0..chunk.len {
            let Some(timestamp) = chunk.timestamp_at(index) else {
                continue;
            };
            if timestamp >= t0 && timestamp <= t1 {
                ts_ms.push(((timestamp - t0) * 1000.0) as f32);
                values.push(chunk.value_at(index).unwrap_or(0.0) as f32);
            }
        }
    }
    if ts_ms.is_empty() {
        out.append_empty();
    } else {
        out.append_raw(ts_ms, values);
    }
}

fn query_lod_series(series: &SeriesStore, t0: f64, t1: f64, level: u8, out: &mut WindowData) {
    let mut buckets = Vec::new();
    for chunk in &series.chunks {
        let lod = &chunk.lod[level as usize - 1];
        for (index, bucket) in lod.buckets.iter().enumerate() {
            let start = chunk.base_ts + f64::from(bucket.start_ms) / 1000.0;
            let end = lod
                .buckets
                .get(index + 1)
                .map(|next| chunk.base_ts + f64::from(next.start_ms) / 1000.0)
                .unwrap_or_else(|| chunk.last_timestamp().unwrap_or(chunk.base_ts));
            if start <= t1 && end >= t0 {
                buckets.push(LodBucket {
                    start_ms: ((start - t0) * 1000.0) as f32,
                    min: bucket.min,
                    max: bucket.max,
                });
            }
        }
    }
    if buckets.is_empty() {
        out.append_empty();
    } else {
        out.append_lod(buckets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CHUNK_CAPACITY, Precision, SeriesWindow};

    fn key(name: &str) -> SeriesKey {
        SeriesKey {
            bus_id: 0,
            can_id: 0x123,
            is_extended: false,
            signal_name: Box::<str>::from(name),
        }
    }

    #[test]
    fn batch_append_register_and_value_lookup() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("speed");
        store.register(key.clone(), SeriesMeta::default()).unwrap();

        store
            .append_batch(&[(key.clone(), vec![(1.0, 10.0), (1.5, 20.0), (2.0, 30.0)])])
            .unwrap();

        assert_eq!(
            store.value_at(&key, 1.5, Direction::Before),
            Some(Sample {
                timestamp: 1.5,
                value: 20.0,
            })
        );
        assert_eq!(
            store.value_at(&key, 1.4, Direction::After),
            Some(Sample {
                timestamp: 1.5,
                value: 20.0,
            })
        );
        assert_eq!(
            store.value_at(&key, 1.6, Direction::Nearest),
            Some(Sample {
                timestamp: 1.5,
                value: 20.0,
            })
        );
    }

    #[test]
    fn out_of_order_batch_is_rejected_and_counted() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("temperature");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(2.0, 20.0), (1.0, 10.0)]).unwrap_err();

        let info = store.session_info();
        assert_eq!(info.out_of_order_count, 1);
        assert_eq!(info.total_samples, 1);
    }

    #[test]
    fn chunk_capacity_is_split_across_store_chunks() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(128 * 1024 * 1024));
        let key = key("large");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        let samples: Vec<(f64, f32)> = (0..CHUNK_CAPACITY as usize + 10)
            .map(|index| (index as f64 / 100.0, index as f32))
            .collect();

        store.append(&key, &samples).unwrap();
        let inner = store.inner.read();
        let series = inner.series.get(&key).unwrap();
        assert_eq!(series.chunks.len(), 2);
        assert_eq!(series.chunks.front().unwrap().len, CHUNK_CAPACITY);
        assert_eq!(series.chunks.back().unwrap().len, 10);
    }

    #[test]
    fn pin_prevents_old_chunk_eviction() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("pinned");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(1.0, 1.0), (2.0, 2.0)]).unwrap();

        let token = store.pin_range(&[key.clone()], 1.0, 2.0);
        store.set_budget(1);
        let info = store.session_info();
        assert!(info.over_budget);
        assert_eq!(info.total_samples, 2);

        store.release_pin(token);
        store.set_budget(1);
        let info = store.session_info();
        assert_eq!(info.total_samples, 0);
    }

    #[test]
    fn raw_window_query_returns_closed_interval() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("window");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store
            .append(&key, &[(1.0, 10.0), (1.5, 20.0), (2.0, 30.0)])
            .unwrap();

        let request = WindowRequest {
            series: std::slice::from_ref(&key),
            t0: 1.0,
            t1: 2.0,
            max_points_per_series: 100,
            level: Some(0),
        };
        let mut out = WindowData::default();
        store.query_window(&request, &mut out).unwrap();

        assert_eq!(out.series.len(), 1);
        match &out.series[0] {
            SeriesWindow::Raw { ts_ms, values } => {
                assert_eq!(ts_ms.len(), 3);
                assert_eq!(values.len(), 3);
            }
            other => panic!("unexpected window: {other:?}"),
        }
    }

    #[test]
    fn duplicate_registration_requires_matching_metadata() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("metadata");
        store.register(key.clone(), SeriesMeta::default()).unwrap();

        let mut changed_precision = SeriesMeta::default();
        changed_precision.precision = Precision::F64;
        assert_eq!(
            store.register(key.clone(), changed_precision),
            Err(AppendError::PrecisionMismatch)
        );

        let mut changed_unit = SeriesMeta::default();
        changed_unit.unit = Box::<str>::from("rpm");
        assert_eq!(
            store.register(key, changed_unit),
            Err(AppendError::MetaMismatch)
        );
    }
}
