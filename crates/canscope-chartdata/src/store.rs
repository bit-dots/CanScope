use std::collections::{HashMap, VecDeque};

use parking_lot::RwLock;

use crate::budget::{MemoryBudget, PinRecord, PinToken};
use crate::chunk::Chunk;
use crate::error::AppendError;
use crate::key::{Precision, SeriesKey, SeriesMeta};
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
        let mut inner = self.inner.write();
        if let Err(error) = validate_f32_entry(&inner, key, samples) {
            record_append_error(&mut inner, error);
            return Err(error);
        }
        for &(timestamp, value) in samples {
            append_one(&mut inner, key, timestamp, f64::from(value))?;
        }
        inner.evict();
        Ok(())
    }

    pub fn append_batch(&self, batch: &[(SeriesKey, Vec<(f64, f32)>)]) -> Result<(), AppendError> {
        let mut inner = self.inner.write();
        if let Err(error) = validate_f32_entries(&inner, batch) {
            record_append_error(&mut inner, error);
            return Err(error);
        }
        for (key, samples) in batch {
            for &(timestamp, value) in samples {
                append_one(&mut inner, key, timestamp, f64::from(value))?;
            }
        }
        inner.evict();
        Ok(())
    }

    pub fn projected_append_bytes_f32(
        &self,
        batch: &[(SeriesKey, Vec<(f64, f32)>)],
        clear_existing: bool,
    ) -> Result<u64, AppendError> {
        let inner = self.inner.read();
        if clear_existing {
            validate_f32_entries_after_clear(&inner, batch)?;
        } else {
            validate_f32_entries(&inner, batch)?;
        }

        let mut simulated_series: HashMap<SeriesKey, (Option<Chunk>, Option<f64>)> =
            HashMap::new();
        let mut projected_bytes = 0_u64;
        for (key, samples) in batch {
            let Some(series) = inner.series.get(key) else {
                return Err(AppendError::UnknownSeries);
            };
            let (chunk, last_timestamp) = simulated_series.entry(key.clone()).or_insert_with(|| {
                if clear_existing {
                    (None, None)
                } else {
                    (series.chunks.back().cloned(), series.last_ts)
                }
            });
            for &(timestamp, value) in samples {
                if let Some(last) = *last_timestamp
                    && timestamp < last
                {
                    return Err(AppendError::OutOfOrder {
                        last,
                        got: timestamp,
                    });
                }
                if chunk.as_ref().is_none_or(|chunk| {
                    chunk.is_full() || chunk.exceeds_time_span(timestamp)
                }) {
                    *chunk = Some(Chunk::new(timestamp, series.meta.precision));
                }
                let Some(chunk) = chunk.as_mut() else {
                    return Err(AppendError::UnknownSeries);
                };
                let lod_lengths_before: [usize; 7] =
                    std::array::from_fn(|index| chunk.lod[index].buckets.len());
                chunk
                    .append(timestamp, f64::from(value))
                    .map_err(|error| match error {
                        crate::chunk::ChunkAppendError::OutOfOrder { last, got } => {
                            AppendError::OutOfOrder { last, got }
                        }
                        crate::chunk::ChunkAppendError::ChunkFull => AppendError::OutOfOrder {
                            last: timestamp,
                            got: timestamp,
                        },
                    })?;
                projected_bytes = projected_bytes.saturating_add(match &chunk.raw {
                    crate::chunk::RawColumn::F32 { .. } => {
                        (std::mem::size_of::<f32>() * 2) as u64
                    }
                    crate::chunk::RawColumn::F64 { .. } => {
                        (std::mem::size_of::<f64>() * 2) as u64
                    }
                });
                for (index, level) in chunk.lod.iter().enumerate() {
                    let added = level.buckets.len().saturating_sub(lod_lengths_before[index]);
                    projected_bytes = projected_bytes.saturating_add(
                        (added * std::mem::size_of::<LodBucket>()) as u64,
                    );
                }
                *last_timestamp = Some(timestamp);
            }
        }
        Ok(projected_bytes)
    }

    pub fn append_f64(&self, key: &SeriesKey, samples: &[(f64, f64)]) -> Result<(), AppendError> {
        let mut inner = self.inner.write();
        if let Err(error) = validate_f64_entry(&inner, key, samples) {
            record_append_error(&mut inner, error);
            return Err(error);
        }
        for &(timestamp, value) in samples {
            append_one(&mut inner, key, timestamp, value)?;
        }
        inner.evict();
        Ok(())
    }

    pub fn append_batch_f64(
        &self,
        batch: &[(SeriesKey, Vec<(f64, f64)>)],
    ) -> Result<(), AppendError> {
        let mut inner = self.inner.write();
        if let Err(error) = validate_f64_entries(&inner, batch) {
            record_append_error(&mut inner, error);
            return Err(error);
        }
        for (key, samples) in batch {
            for &(timestamp, value) in samples {
                append_one(&mut inner, key, timestamp, value)?;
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

    pub fn evict_oldest_fraction(&self, fraction: f64) -> u64 {
        if !fraction.is_finite() || fraction <= 0.0 {
            return 0;
        }
        let fraction = fraction.min(1.0);
        let mut inner = self.inner.write();
        let target_bytes = (inner.total_bytes() as f64 * fraction).ceil() as u64;
        let mut evicted_bytes = 0u64;
        while evicted_bytes < target_bytes {
            let Some(chunk_bytes) = inner.evict_oldest_chunk() else {
                break;
            };
            evicted_bytes = evicted_bytes.saturating_add(chunk_bytes);
        }
        evicted_bytes
    }

    pub fn clear(&self) {
        let mut inner = self.inner.write();
        inner.series.clear();
        inner.pins.clear();
        inner.out_of_order_count = 0;
        inner.version = inner.version.saturating_add(1);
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

    pub fn sample_count(&self, keys: &[SeriesKey]) -> u64 {
        let inner = self.inner.read();
        keys.iter().fold(0_u64, |total, key| {
            total.saturating_add(
                inner
                    .series
                    .get(key)
                    .map_or(0, |series| series.total_samples),
            )
        })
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

        let mut candidates: Vec<Sample> = Vec::with_capacity(2);
        let mut left = 0usize;
        let mut right = series.chunks.len();
        while left < right {
            let middle = left + (right - left) / 2;
            let chunk = &series.chunks[middle];
            if chunk.last_timestamp().is_some_and(|last| last < timestamp) {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        let chunk_index = left;

        if chunk_index < series.chunks.len() {
            let chunk = &series.chunks[chunk_index];
            if let Some(sample) = chunk_binary_sample(chunk, timestamp, Direction::Before) {
                candidates.push(sample);
            }
            if let Some(sample) = chunk_binary_sample(chunk, timestamp, Direction::After) {
                candidates.push(sample);
            }
        }

        if let Some(before_chunk) = series
            .chunks
            .iter()
            .take(chunk_index)
            .rev()
            .find_map(|chunk| chunk_binary_sample(chunk, timestamp, Direction::Before))
        {
            candidates.push(before_chunk);
        }
        if let Some(after_chunk) = series
            .chunks
            .iter()
            .skip(chunk_index)
            .find_map(|chunk| chunk_binary_sample(chunk, timestamp, Direction::After))
        {
            candidates.push(after_chunk);
        }

        candidates
            .into_iter()
            .filter(|sample| match direction {
                Direction::Before => sample.timestamp <= timestamp,
                Direction::After => sample.timestamp >= timestamp,
                Direction::Nearest => true,
            })
            .min_by(|left, right| match direction {
                Direction::Before => right.timestamp.total_cmp(&left.timestamp),
                Direction::After => left.timestamp.total_cmp(&right.timestamp),
                Direction::Nearest => {
                    let left_distance = (left.timestamp - timestamp).abs();
                    let right_distance = (right.timestamp - timestamp).abs();
                    left_distance
                        .total_cmp(&right_distance)
                        .then_with(|| left.timestamp.total_cmp(&right.timestamp))
                }
            })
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

fn validate_f32_entry(
    inner: &StoreInner,
    key: &SeriesKey,
    samples: &[(f64, f32)],
) -> Result<(), AppendError> {
    validate_entry(
        inner,
        key,
        Precision::F32,
        samples.iter().map(|(timestamp, _)| *timestamp),
    )
}

fn validate_f32_entries(
    inner: &StoreInner,
    batch: &[(SeriesKey, Vec<(f64, f32)>)],
) -> Result<(), AppendError> {
    let mut last_by_key: HashMap<SeriesKey, f64> = HashMap::new();
    for (key, samples) in batch {
        validate_entry(
            inner,
            key,
            Precision::F32,
            samples.iter().map(|(timestamp, _)| *timestamp),
        )?;
        let mut last = last_by_key
            .get(key)
            .copied()
            .or_else(|| inner.series.get(key).and_then(|series| series.last_ts));
        for &(timestamp, _) in samples {
            if let Some(previous) = last {
                if timestamp < previous {
                    return Err(AppendError::OutOfOrder {
                        last: previous,
                        got: timestamp,
                    });
                }
            }
            last = Some(timestamp);
        }
        if !samples.is_empty() {
            last_by_key.insert(key.clone(), last.unwrap());
        }
    }
    Ok(())
}

fn validate_f32_entries_after_clear(
    inner: &StoreInner,
    batch: &[(SeriesKey, Vec<(f64, f32)>)],
) -> Result<(), AppendError> {
    let mut last_by_key: HashMap<SeriesKey, f64> = HashMap::new();
    for (key, samples) in batch {
        let Some(series) = inner.series.get(key) else {
            return Err(AppendError::UnknownSeries);
        };
        if series.meta.precision != Precision::F32 {
            return Err(AppendError::PrecisionMismatch);
        }
        let mut last = last_by_key.get(key).copied();
        for &(timestamp, _) in samples {
            if let Some(previous) = last
                && timestamp < previous
            {
                return Err(AppendError::OutOfOrder {
                    last: previous,
                    got: timestamp,
                });
            }
            last = Some(timestamp);
        }
        if let Some(last) = last {
            last_by_key.insert(key.clone(), last);
        }
    }
    Ok(())
}

fn validate_f64_entry(
    inner: &StoreInner,
    key: &SeriesKey,
    samples: &[(f64, f64)],
) -> Result<(), AppendError> {
    validate_entry(
        inner,
        key,
        Precision::F64,
        samples.iter().map(|(timestamp, _)| *timestamp),
    )
}

fn validate_f64_entries(
    inner: &StoreInner,
    batch: &[(SeriesKey, Vec<(f64, f64)>)],
) -> Result<(), AppendError> {
    let mut last_by_key: HashMap<SeriesKey, f64> = HashMap::new();
    for (key, samples) in batch {
        validate_entry(
            inner,
            key,
            Precision::F64,
            samples.iter().map(|(timestamp, _)| *timestamp),
        )?;
        let mut last = last_by_key
            .get(key)
            .copied()
            .or_else(|| inner.series.get(key).and_then(|series| series.last_ts));
        for &(timestamp, _) in samples {
            if let Some(previous) = last {
                if timestamp < previous {
                    return Err(AppendError::OutOfOrder {
                        last: previous,
                        got: timestamp,
                    });
                }
            }
            last = Some(timestamp);
        }
        if !samples.is_empty() {
            last_by_key.insert(key.clone(), last.unwrap());
        }
    }
    Ok(())
}

fn validate_entry(
    inner: &StoreInner,
    key: &SeriesKey,
    precision: Precision,
    timestamps: impl Iterator<Item = f64>,
) -> Result<(), AppendError> {
    let Some(series) = inner.series.get(key) else {
        return Err(AppendError::UnknownSeries);
    };
    if series.meta.precision != precision {
        return Err(AppendError::PrecisionMismatch);
    }
    let mut last = series.last_ts;
    for timestamp in timestamps {
        if let Some(previous) = last {
            if timestamp < previous {
                return Err(AppendError::OutOfOrder {
                    last: previous,
                    got: timestamp,
                });
            }
        }
        last = Some(timestamp);
    }
    Ok(())
}

fn record_append_error(inner: &mut StoreInner, error: AppendError) {
    if matches!(error, AppendError::OutOfOrder { .. }) {
        inner.out_of_order_count = inner.out_of_order_count.saturating_add(1);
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
            return Err(AppendError::OutOfOrder {
                last,
                got: timestamp,
            });
        }
    }

    let needs_new_chunk = store.chunks.is_empty()
        || store
            .chunks
            .back()
            .is_some_and(|chunk| chunk.is_full() || chunk.exceeds_time_span(timestamp));
    if needs_new_chunk {
        let mut chunk = Chunk::new(timestamp, store.meta.precision);
        chunk.pin_count = inner
            .pins
            .iter()
            .filter(|pin| pin.series.contains(key) && pin.t0 <= timestamp && pin.t1 >= timestamp)
            .count() as u32;
        store.chunks.push_back(chunk);
    }

    let chunk = store.chunks.back_mut().ok_or(AppendError::UnknownSeries)?;
    let lod_lengths_before: [usize; 7] =
        std::array::from_fn(|index| chunk.lod[index].buckets.len());
    match chunk.append(timestamp, value) {
        Ok(()) => {
            store.last_ts = Some(timestamp);
            store.total_samples = store.total_samples.saturating_add(1);
            let raw_sample_bytes = match chunk.raw {
                crate::chunk::RawColumn::F32 { .. } => std::mem::size_of::<f32>() * 2,
                crate::chunk::RawColumn::F64 { .. } => std::mem::size_of::<f64>() * 2,
            };
            store.bytes_raw = store.bytes_raw.saturating_add(raw_sample_bytes as u64);
            for (index, lod) in chunk.lod.iter().enumerate() {
                let added = lod.buckets.len().saturating_sub(lod_lengths_before[index]);
                store.bytes_lod = store
                    .bytes_lod
                    .saturating_add((added * std::mem::size_of::<LodBucket>()) as u64);
            }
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

impl SeriesStore {}

fn chunk_raw_bytes(chunk: &Chunk) -> u64 {
    match &chunk.raw {
        crate::chunk::RawColumn::F32 { ts_ms, values } => {
            ((ts_ms.len() + values.len()) * std::mem::size_of::<f32>()) as u64
        }
        crate::chunk::RawColumn::F64 { ts_ms, values } => {
            ((ts_ms.len() + values.len()) * std::mem::size_of::<f64>()) as u64
        }
    }
}

fn chunk_lod_bytes(chunk: &Chunk) -> u64 {
    chunk
        .lod
        .iter()
        .map(|level| level.buckets.len() * std::mem::size_of::<LodBucket>())
        .sum::<usize>() as u64
}

impl StoreInner {
    fn total_bytes(&self) -> u64 {
        self.series
            .values()
            .map(|series| series.bytes_raw.saturating_add(series.bytes_lod))
            .fold(0u64, u64::saturating_add)
    }

    fn evict_oldest_chunk(&mut self) -> Option<u64> {
        let (_, key, chunk_index) = self
            .series
            .iter()
            .filter_map(|(key, series)| {
                series
                    .chunks
                    .iter()
                    .enumerate()
                    .find(|(_, chunk)| chunk.pin_count == 0)
                    .map(|(index, chunk)| (chunk.base_ts, key.clone(), index))
            })
            .min_by(|left, right| left.0.total_cmp(&right.0))?;
        let series = self.series.get_mut(&key)?;
        let chunk = series.chunks.remove(chunk_index)?;
        let freed_bytes = chunk_raw_bytes(&chunk).saturating_add(chunk_lod_bytes(&chunk));
        series.total_samples = series.total_samples.saturating_sub(chunk.len as u64);
        series.bytes_raw = series.bytes_raw.saturating_sub(chunk_raw_bytes(&chunk));
        series.bytes_lod = series.bytes_lod.saturating_sub(chunk_lod_bytes(&chunk));
        series.last_ts = series.chunks.back().and_then(Chunk::last_timestamp);
        self.version = self.version.saturating_add(1);
        Some(freed_bytes)
    }

    fn evict(&mut self) {
        while self.total_bytes() > self.budget.total_limit_bytes {
            if self.evict_oldest_chunk().is_none() {
                break;
            }
        }
    }
}

fn chunk_overlaps(chunk: &Chunk, t0: f64, t1: f64) -> bool {
    let chunk_start = chunk.first_timestamp().unwrap_or(chunk.base_ts);
    let chunk_end = chunk.last_timestamp().unwrap_or(chunk.base_ts);
    chunk_start <= t1 && chunk_end >= t0
}

fn chunk_binary_sample(chunk: &Chunk, timestamp: f64, direction: Direction) -> Option<Sample> {
    let mut left = 0usize;
    let mut right = chunk.len;
    while left < right {
        let middle = left + (right - left) / 2;
        if chunk.timestamp_at(middle)? < timestamp {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    match direction {
        Direction::Before => {
            if left == 0 {
                None
            } else {
                let index = left - 1;
                Some(Sample {
                    timestamp: chunk.timestamp_at(index)?,
                    value: chunk.value_at(index)?,
                })
            }
        }
        Direction::After => (left < chunk.len).then(|| Sample {
            timestamp: chunk.timestamp_at(left).unwrap_or(timestamp),
            value: chunk.value_at(left).unwrap_or(0.0),
        }),
        Direction::Nearest => {
            let after = if left < chunk.len {
                Some(Sample {
                    timestamp: chunk.timestamp_at(left)?,
                    value: chunk.value_at(left)?,
                })
            } else {
                None
            };
            let before = if left > 0 {
                let index = left - 1;
                Some(Sample {
                    timestamp: chunk.timestamp_at(index)?,
                    value: chunk.value_at(index)?,
                })
            } else {
                None
            };
            match (before, after) {
                (Some(before), Some(after)) => {
                    let before_distance = (timestamp - before.timestamp).abs();
                    let after_distance = (after.timestamp - timestamp).abs();
                    if after_distance < before_distance {
                        Some(after)
                    } else {
                        Some(before)
                    }
                }
                (Some(before), None) => Some(before),
                (None, Some(after)) => Some(after),
                (None, None) => None,
            }
        }
    }
}

fn select_unified_level(inner: &StoreInner, request: &WindowRequest<'_>) -> u8 {
    let mut counts_by_level = vec![0usize; (MAX_LOD_LEVEL + 1) as usize];
    for level in 0..=MAX_LOD_LEVEL as usize {
        let mut max_for_series = 0usize;
        for key in request.series {
            let Some(series) = inner.series.get(key) else {
                continue;
            };
            let mut count = 0usize;
            for chunk in visible_chunks(series, request.t0, request.t1) {
                if level == 0 {
                    count += count_raw_in_chunk(chunk, request.t0, request.t1);
                } else {
                    count +=
                        count_visible_buckets(chunk, &chunk.lod[level - 1], request.t0, request.t1);
                }
            }
            max_for_series = max_for_series.max(count);
        }
        counts_by_level[level] = max_for_series;
    }
    crate::lod::select_lod_level(&counts_by_level, request.max_points_per_series)
}

fn count_visible_buckets(chunk: &Chunk, lod: &LodLevel, t0: f64, t1: f64) -> usize {
    if lod.buckets.is_empty() {
        return 0;
    }

    let bucket_start = |index: usize| {
        let bucket = lod.buckets[index];
        chunk.base_ts + f64::from(bucket.start_ms) / 1000.0
    };

    let mut lower_left = 0usize;
    let mut lower_right = lod.buckets.len();
    while lower_left < lower_right {
        let middle = lower_left + (lower_right - lower_left) / 2;
        if bucket_start(middle) < t0 {
            lower_left = middle + 1;
        } else {
            lower_right = middle;
        }
    }
    let first = lower_left.saturating_sub(1);

    let mut upper_left = 0usize;
    let mut upper_right = lod.buckets.len();
    while upper_left < upper_right {
        let middle = upper_left + (upper_right - upper_left) / 2;
        if bucket_start(middle) <= t1 {
            upper_left = middle + 1;
        } else {
            upper_right = middle;
        }
    }
    upper_left.saturating_sub(first)
}

fn visible_chunks<'a>(
    series: &'a SeriesStore,
    t0: f64,
    t1: f64,
) -> impl Iterator<Item = &'a Chunk> {
    let mut left = 0usize;
    let mut right = series.chunks.len();
    while left < right {
        let middle = left + (right - left) / 2;
        let chunk = &series.chunks[middle];
        if chunk.last_timestamp().is_some_and(|last| last < t0) {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    series
        .chunks
        .iter()
        .skip(left)
        .take_while(move |chunk| chunk.first_timestamp().is_some_and(|first| first <= t1))
}

fn count_raw_in_chunk(chunk: &Chunk, t0: f64, t1: f64) -> usize {
    first_sample_after(chunk, t1).saturating_sub(first_sample_at_or_after(chunk, t0))
}

fn first_sample_at_or_after(chunk: &Chunk, timestamp: f64) -> usize {
    let mut left = 0usize;
    let mut right = chunk.len;
    while left < right {
        let middle = left + (right - left) / 2;
        if chunk
            .timestamp_at(middle)
            .is_some_and(|value| value < timestamp)
        {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    left
}

fn first_sample_after(chunk: &Chunk, timestamp: f64) -> usize {
    let mut left = 0usize;
    let mut right = chunk.len;
    while left < right {
        let middle = left + (right - left) / 2;
        if chunk
            .timestamp_at(middle)
            .is_some_and(|value| value <= timestamp)
        {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    left
}

fn query_raw_series(series: &SeriesStore, t0: f64, t1: f64, out: &mut WindowData) {
    let (mut ts_ms, mut values) = out.take_raw_buffers();
    ts_ms.clear();
    values.clear();
    for chunk in visible_chunks(series, t0, t1) {
        let first = first_sample_at_or_after(chunk, t0);
        let end = first_sample_after(chunk, t1);
        for index in first..end {
            let timestamp = chunk.timestamp_at(index).unwrap_or(t0);
            ts_ms.push(((timestamp - t0) * 1000.0) as f32);
            values.push(chunk.value_at(index).unwrap_or(0.0));
        }
    }
    if ts_ms.is_empty() {
        out.append_empty();
    } else {
        out.append_raw(ts_ms, values);
    }
}

fn query_lod_series(series: &SeriesStore, t0: f64, t1: f64, level: u8, out: &mut WindowData) {
    let mut buckets = out.take_lod_buckets();
    buckets.clear();
    for chunk in visible_chunks(series, t0, t1) {
        let lod = &chunk.lod[level as usize - 1];
        let mut left = 0usize;
        let mut right = lod.buckets.len();
        while left < right {
            let middle = left + (right - left) / 2;
            let bucket = lod.buckets[middle];
            let start = chunk.base_ts + f64::from(bucket.start_ms) / 1000.0;
            if start < t0 {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        let first = left.saturating_sub(1);

        let mut upper_left = 0usize;
        let mut upper_right = lod.buckets.len();
        while upper_left < upper_right {
            let middle = upper_left + (upper_right - upper_left) / 2;
            let bucket = lod.buckets[middle];
            let start = chunk.base_ts + f64::from(bucket.start_ms) / 1000.0;
            if start <= t1 {
                upper_left = middle + 1;
            } else {
                upper_right = middle;
            }
        }
        let end = upper_left;

        for (index, bucket) in lod.buckets.iter().enumerate().take(end).skip(first) {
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
    fn projected_append_bytes_match_store_accounting() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("speed");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(1.0, 10.0)]).unwrap();
        let batch = vec![(key.clone(), vec![(1.5, 20.0), (165.1, 30.0)])];
        let before = store.session_info();

        let projected = store
            .projected_append_bytes_f32(&batch, false)
            .unwrap();
        store.append_batch(&batch).unwrap();
        let after = store.session_info();

        assert_eq!(
            projected,
            after.raw_bytes + after.lod_bytes - before.raw_bytes - before.lod_bytes
        );

        let reset_store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        reset_store
            .register(key.clone(), SeriesMeta::default())
            .unwrap();
        reset_store.append(&key, &[(50.0, 40.0)]).unwrap();
        let projected_after_clear = reset_store
            .projected_append_bytes_f32(&batch, true)
            .unwrap();
        reset_store.clear();
        reset_store
            .register(key.clone(), SeriesMeta::default())
            .unwrap();
        reset_store.append_batch(&batch).unwrap();
        let after_clear = reset_store.session_info();
        assert_eq!(
            projected_after_clear,
            after_clear.raw_bytes + after_clear.lod_bytes
        );
    }

    #[test]
    fn clear_removes_samples_and_invalidates_pins() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("speed");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(1.0, 10.0)]).unwrap();
        let pin = store.pin_range(std::slice::from_ref(&key), 0.0, 2.0);

        store.clear();

        assert_eq!(store.session_info().series_count, 0);
        assert_eq!(store.session_info().total_samples, 0);
        assert_eq!(store.value_at(&key, 1.0, Direction::Nearest), None);
        store.release_pin(pin);
    }

    #[test]
    fn out_of_order_batch_is_rejected_and_counted() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("temperature");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(2.0, 20.0), (1.0, 10.0)]).unwrap_err();

        let info = store.session_info();
        assert_eq!(info.out_of_order_count, 1);
        assert_eq!(info.total_samples, 0);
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

    #[test]
    fn sparse_samples_split_by_time_span() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("sparse");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(0.0, 1.0), (200.0, 2.0)]).unwrap();

        let inner = store.inner.read();
        let series = inner.series.get(&key).unwrap();
        assert_eq!(series.chunks.len(), 2);
    }

    #[test]
    fn f64_append_and_raw_query_preserve_value() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("f64");
        let mut meta = SeriesMeta::default();
        meta.precision = Precision::F64;
        store.register(key.clone(), meta).unwrap();
        store.append_f64(&key, &[(1.0, 1.123456789012345)]).unwrap();

        let request = WindowRequest {
            series: std::slice::from_ref(&key),
            t0: 1.0,
            t1: 1.0,
            max_points_per_series: 100,
            level: Some(0),
        };
        let mut out = WindowData::default();
        store.query_window(&request, &mut out).unwrap();
        match &out.series[0] {
            SeriesWindow::Raw { values, .. } => {
                assert_eq!(values[0], 1.123456789012345);
            }
            other => panic!("unexpected window: {other:?}"),
        }
    }

    #[test]
    fn unified_level_uses_maximum_per_series_count() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let keys = [key("a"), key("b")];
        for key in &keys {
            store.register(key.clone(), SeriesMeta::default()).unwrap();
            let samples: Vec<(f64, f32)> = (0..64)
                .map(|index| (index as f64 / 100.0, index as f32))
                .collect();
            store.append(key, &samples).unwrap();
        }

        let request = WindowRequest {
            series: &keys,
            t0: 0.0,
            t1: 0.63,
            max_points_per_series: 16,
            level: None,
        };
        let mut out = WindowData::default();
        store.query_window(&request, &mut out).unwrap();
        assert!(out.level <= 2);
    }

    #[test]
    fn f32_append_rejects_f64_series() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("f64-rejected");
        let mut meta = SeriesMeta::default();
        meta.precision = Precision::F64;
        store.register(key.clone(), meta).unwrap();

        assert_eq!(
            store.append(&key, &[(1.0, 1.25)]),
            Err(AppendError::PrecisionMismatch)
        );
        assert_eq!(store.session_info().total_samples, 0);
    }

    #[test]
    fn out_of_order_batch_has_no_partial_write() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("atomic");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(1.0, 10.0)]).unwrap();

        assert_eq!(
            store.append_batch(&[(key.clone(), vec![(2.0, 20.0), (1.5, 15.0)],)]),
            Err(AppendError::OutOfOrder {
                last: 2.0,
                got: 1.5,
            })
        );
        assert_eq!(store.session_info().total_samples, 1);
    }

    #[test]
    fn sparse_chunk_bytes_follow_actual_lengths() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(16 * 1024 * 1024));
        let key = key("sparse-bytes");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        store.append(&key, &[(0.0, 1.0), (200.0, 2.0)]).unwrap();

        let info = store.session_info();
        assert!(info.raw_bytes < 256 * 1024);
        assert_eq!(info.total_samples, 2);
    }

    #[test]
    fn evict_oldest_fraction_discards_earliest_curve_chunks() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(64 * 1024 * 1024));
        let key = key("evict-oldest");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        let samples = (0..CHUNK_CAPACITY * 2)
            .map(|index| (index as f64 / 100.0, index as f32))
            .collect::<Vec<_>>();
        store.append(&key, &samples).unwrap();
        let before = store.session_info();

        let evicted = store.evict_oldest_fraction(0.5);

        let after = store.session_info();
        assert!(evicted > 0);
        assert_eq!(after.total_samples, CHUNK_CAPACITY as u64);
        assert_eq!(
            after.raw_bytes.saturating_add(after.lod_bytes),
            before
                .raw_bytes
                .saturating_add(before.lod_bytes)
                .saturating_sub(evicted)
        );
        assert!(store.value_at(&key, 0.0, Direction::Before).is_none());
        assert!(store.value_at(&key, 200.0, Direction::Nearest).is_some());
    }

    #[test]
    fn evict_oldest_fraction_respects_pinned_chunks() {
        let store = ChartDataStore::new(MemoryBudget::with_limit(64 * 1024 * 1024));
        let key = key("evict-pinned");
        store.register(key.clone(), SeriesMeta::default()).unwrap();
        let samples = (0..CHUNK_CAPACITY * 2)
            .map(|index| (index as f64 / 100.0, index as f32))
            .collect::<Vec<_>>();
        store.append(&key, &samples).unwrap();
        let token = store.pin_range(std::slice::from_ref(&key), 0.0, 100.0);

        let evicted = store.evict_oldest_fraction(0.9);

        assert!(evicted > 0);
        assert_eq!(store.session_info().total_samples, CHUNK_CAPACITY as u64);
        assert!(store.value_at(&key, 0.0, Direction::Nearest).is_some());
        assert!(store.value_at(&key, 200.0, Direction::After).is_none());
        store.append(&key, &[(200.0, 3.0)]).unwrap();
        assert_eq!(
            store.session_info().total_samples,
            CHUNK_CAPACITY as u64 + 1
        );
        store.release_pin(token);
    }
}
