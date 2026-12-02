pub const CHUNK_CAPACITY: usize = 16_384;
pub const CHUNK_TIME_SPAN_MS: f64 = 164_000.0;

use crate::key::Precision;
use crate::lod::{LodLevel, MAX_LOD_LEVEL, lod_bucket_size};

#[derive(Clone, Debug, PartialEq)]
pub enum RawColumn {
    F32 { ts_ms: Vec<f32>, values: Vec<f32> },
    F64 { ts_ms: Vec<f64>, values: Vec<f64> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub base_ts: f64,
    pub len: usize,
    pub raw: RawColumn,
    pub lod: Vec<LodLevel>,
    pub pin_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChunkAppendError {
    OutOfOrder { last: f64, got: f64 },
    ChunkFull,
}

impl Chunk {
    pub fn new(base_ts: f64, precision: Precision) -> Self {
        let raw = match precision {
            Precision::F32 => RawColumn::F32 {
                ts_ms: Vec::with_capacity(CHUNK_CAPACITY),
                values: Vec::with_capacity(CHUNK_CAPACITY),
            },
            Precision::F64 => RawColumn::F64 {
                ts_ms: Vec::with_capacity(CHUNK_CAPACITY),
                values: Vec::with_capacity(CHUNK_CAPACITY),
            },
        };

        Self {
            base_ts,
            len: 0,
            raw,
            lod: (1..=MAX_LOD_LEVEL)
                .map(|level| LodLevel {
                    bucket_size: lod_bucket_size(level),
                    buckets: Vec::new(),
                })
                .collect(),
            pin_count: 0,
        }
    }

    pub fn precision(&self) -> Precision {
        match self.raw {
            RawColumn::F32 { .. } => Precision::F32,
            RawColumn::F64 { .. } => Precision::F64,
        }
    }

    pub fn is_full(&self) -> bool {
        self.len >= CHUNK_CAPACITY
    }

    pub fn exceeds_time_span(&self, timestamp: f64) -> bool {
        self.len > 0 && (timestamp - self.base_ts).abs() * 1000.0 > CHUNK_TIME_SPAN_MS
    }

    pub fn append(&mut self, timestamp: f64, value: f64) -> Result<(), ChunkAppendError> {
        if self.is_full() {
            return Err(ChunkAppendError::ChunkFull);
        }

        if let Some(last) = self.last_timestamp() {
            if timestamp < last {
                return Err(ChunkAppendError::OutOfOrder {
                    last,
                    got: timestamp,
                });
            }
        }

        let relative_ms = (timestamp - self.base_ts) * 1000.0;
        match &mut self.raw {
            RawColumn::F32 { ts_ms, values } => {
                ts_ms.push(relative_ms as f32);
                values.push(value as f32);
            }
            RawColumn::F64 { ts_ms, values } => {
                ts_ms.push(relative_ms);
                values.push(value);
            }
        }

        let lod_value = value as f32;
        let lod_timestamp = relative_ms as f32;
        for lod_level in &mut self.lod {
            lod_level.append(self.len, lod_timestamp, lod_value);
        }
        self.len += 1;
        Ok(())
    }

    pub fn timestamp_at(&self, index: usize) -> Option<f64> {
        if index >= self.len {
            return None;
        }

        let relative_ms = match &self.raw {
            RawColumn::F32 { ts_ms, .. } => f64::from(ts_ms[index]),
            RawColumn::F64 { ts_ms, .. } => ts_ms[index],
        };
        Some(self.base_ts + relative_ms / 1000.0)
    }

    pub fn value_at(&self, index: usize) -> Option<f64> {
        if index >= self.len {
            return None;
        }

        match &self.raw {
            RawColumn::F32 { values, .. } => Some(f64::from(values[index])),
            RawColumn::F64 { values, .. } => Some(values[index]),
        }
    }

    pub fn last_timestamp(&self) -> Option<f64> {
        if self.len == 0 {
            None
        } else {
            self.timestamp_at(self.len - 1)
        }
    }

    pub fn first_timestamp(&self) -> Option<f64> {
        self.timestamp_at(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_chunk_appends_relative_milliseconds() {
        let mut chunk = Chunk::new(10.0, Precision::F32);

        chunk.append(10.0, 1.25).unwrap();
        chunk.append(10.010, 2.5).unwrap();

        assert_eq!(chunk.len, 2);
        assert_eq!(chunk.precision(), Precision::F32);
        assert_eq!(chunk.timestamp_at(0), Some(10.0));
        let timestamp = chunk.timestamp_at(1).unwrap();
        assert!((timestamp - 10.010).abs() <= 0.000001);
        assert_eq!(chunk.value_at(0), Some(1.25));
        assert_eq!(chunk.value_at(1), Some(2.5));
    }

    #[test]
    fn f64_chunk_preserves_values_and_relative_milliseconds() {
        let mut chunk = Chunk::new(10.0, Precision::F64);
        chunk.append(10.00123456789, 1.1234567890123).unwrap();

        assert_eq!(chunk.precision(), Precision::F64);
        assert_eq!(chunk.timestamp_at(0), Some(10.00123456789));
        assert_eq!(chunk.value_at(0), Some(1.1234567890123));
    }

    #[test]
    fn equal_timestamps_are_allowed() {
        let mut chunk = Chunk::new(0.0, Precision::F32);
        chunk.append(1.0, 10.0).unwrap();
        chunk.append(1.0, 20.0).unwrap();

        assert_eq!(chunk.len, 2);
        assert_eq!(chunk.value_at(0), Some(10.0));
        assert_eq!(chunk.value_at(1), Some(20.0));
    }

    #[test]
    fn out_of_order_append_is_rejected_without_mutation() {
        let mut chunk = Chunk::new(0.0, Precision::F32);
        chunk.append(2.0, 20.0).unwrap();

        let error = chunk.append(1.0, 10.0).unwrap_err();

        assert_eq!(
            error,
            ChunkAppendError::OutOfOrder {
                last: 2.0,
                got: 1.0
            }
        );
        assert_eq!(chunk.len, 1);
        assert_eq!(chunk.value_at(0), Some(20.0));
    }

    #[test]
    fn chunk_reaches_fixed_capacity() {
        let mut chunk = Chunk::new(0.0, Precision::F32);
        for index in 0..CHUNK_CAPACITY {
            chunk.append(index as f64 / 100.0, index as f64).unwrap();
        }

        assert!(chunk.is_full());
        assert_eq!(chunk.len, CHUNK_CAPACITY);
        assert_eq!(
            chunk.append(CHUNK_CAPACITY as f64 / 100.0, 1.0),
            Err(ChunkAppendError::ChunkFull)
        );
        assert_eq!(chunk.len, CHUNK_CAPACITY);
    }

    #[test]
    fn raw_arrays_keep_only_written_samples() {
        let mut chunk = Chunk::new(5.0, Precision::F32);
        chunk.append(5.1, 3.0).unwrap();

        match &chunk.raw {
            RawColumn::F32 { ts_ms, values } => {
                assert_eq!(ts_ms.len(), 1);
                assert_eq!(values.len(), 1);
            }
            RawColumn::F64 { .. } => panic!("expected F32 column"),
        }
    }
}
