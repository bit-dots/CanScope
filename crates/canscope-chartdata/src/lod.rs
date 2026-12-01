use std::cmp::Ordering;

pub const MAX_LOD_LEVEL: u8 = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct LodBucket {
    pub start_ms: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LodLevel {
    pub bucket_size: usize,
    pub buckets: Vec<LodBucket>,
}

pub fn lod_bucket_size(level: u8) -> usize {
    debug_assert!((1..=MAX_LOD_LEVEL).contains(&level));
    4usize.pow(u32::from(level))
}

pub fn select_lod_level(bucket_counts_by_level: &[usize], max_points: u32) -> u8 {
    if bucket_counts_by_level.is_empty() {
        return 0;
    }

    let limit = max_points as usize;
    for (level, count) in bucket_counts_by_level.iter().enumerate() {
        if *count <= limit {
            return level as u8;
        }
    }

    MAX_LOD_LEVEL
}

impl LodLevel {
    pub fn append(&mut self, sample_index: usize, start_ms: f32, value: f32) {
        let bucket_index = sample_index / self.bucket_size;
        let is_new_bucket = sample_index % self.bucket_size == 0;

        if is_new_bucket {
            self.buckets.push(LodBucket {
                start_ms,
                min: value,
                max: value,
            });
            return;
        }

        if let Some(bucket) = self.buckets.get_mut(bucket_index) {
            bucket.min = match bucket.min.partial_cmp(&value) {
                Some(Ordering::Greater) => value,
                _ => bucket.min,
            };
            bucket.max = match bucket.max.partial_cmp(&value) {
                Some(Ordering::Less) => value,
                _ => bucket.max,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{Chunk, Precision};

    fn brute_lod(values: &[f32], bucket_size: usize) -> Vec<LodBucket> {
        let mut buckets = Vec::new();
        for (bucket_index, values_in_bucket) in values.chunks(bucket_size).enumerate() {
            let _ = bucket_index;
            buckets.push(LodBucket {
                start_ms: (bucket_index * bucket_size) as f32,
                min: values_in_bucket
                    .iter()
                    .copied()
                    .min_by(|a, b| a.partial_cmp(b).unwrap())
                    .unwrap(),
                max: values_in_bucket
                    .iter()
                    .copied()
                    .max_by(|a, b| a.partial_cmp(b).unwrap())
                    .unwrap(),
            });
        }
        buckets
    }

    #[test]
    fn lod_levels_use_four_times_bucket_growth() {
        assert_eq!(lod_bucket_size(1), 4);
        assert_eq!(lod_bucket_size(2), 16);
        assert_eq!(lod_bucket_size(7), 16_384);
    }

    #[test]
    fn partial_last_bucket_contains_written_samples_only() {
        let mut chunk = Chunk::new(0.0, Precision::F32);
        chunk.append(0.0, 5.0).unwrap();
        chunk.append(0.001, -2.0).unwrap();
        chunk.append(0.002, 9.0).unwrap();

        assert_eq!(chunk.lod[0].buckets.len(), 1);
        assert_eq!(chunk.lod[0].buckets[0].min, -2.0);
        assert_eq!(chunk.lod[0].buckets[0].max, 9.0);
    }

    proptest! {
        #[test]
        fn lod_matches_brute_force(values in proptest::collection::vec(-1_000.0f32..1_000.0f32, 0..300)) {
            let mut chunk = Chunk::new(0.0, Precision::F32);
            for (index, value) in values.iter().enumerate() {
                chunk.append(index as f64 / 1000.0, f64::from(*value)).unwrap();
            }

            for lod_level in &chunk.lod {
                let brute = brute_lod(&values, lod_level.bucket_size);
                prop_assert_eq!(lod_level.buckets.len(), brute.len());
                for (actual, expected) in lod_level.buckets.iter().zip(brute) {
                    prop_assert_eq!(actual.min, expected.min);
                    prop_assert_eq!(actual.max, expected.max);
                    prop_assert_eq!(actual.start_ms, expected.start_ms);
                }
            }
        }
    }
}
