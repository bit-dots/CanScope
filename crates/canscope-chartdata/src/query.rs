use crate::key::SeriesKey;
use crate::lod::{LodBucket, MAX_LOD_LEVEL, lod_bucket_size};

#[derive(Debug, Clone)]
pub struct WindowRequest<'a> {
    pub series: &'a [SeriesKey],
    pub t0: f64,
    pub t1: f64,
    pub max_points_per_series: u32,
    pub level: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SeriesWindow {
    Raw { ts_ms: Vec<f32>, values: Vec<f64> },
    Lod { buckets: Vec<LodBucket> },
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowData {
    pub base_ts: f64,
    pub level: u8,
    pub series: Vec<SeriesWindow>,
    raw_pools: Vec<(Vec<f32>, Vec<f64>)>,
    lod_pools: Vec<Vec<LodBucket>>,
}

impl Default for WindowData {
    fn default() -> Self {
        Self {
            base_ts: 0.0,
            level: 0,
            series: Vec::new(),
            raw_pools: Vec::new(),
            lod_pools: Vec::new(),
        }
    }
}

impl WindowData {
    pub fn prepare(&mut self, base_ts: f64, level: u8, series_count: usize) {
        self.base_ts = base_ts;
        self.level = level;

        for window_index in 0..self.series.len() {
            let window = &mut self.series[window_index];
            match window {
                SeriesWindow::Raw { ts_ms, values } => {
                    ts_ms.clear();
                    values.clear();
                    self.raw_pools
                        .push((std::mem::take(ts_ms), std::mem::take(values)));
                }
                SeriesWindow::Lod { buckets } => {
                    self.lod_pools.push(std::mem::take(buckets));
                }
                SeriesWindow::Empty => {}
            }
        }
        self.series.clear();
        self.series.reserve(series_count);
    }

    pub fn append_empty(&mut self) {
        self.series.push(SeriesWindow::Empty);
    }

    pub fn take_raw_buffers(&mut self) -> (Vec<f32>, Vec<f64>) {
        self.raw_pools.pop().unwrap_or_default()
    }

    pub fn append_raw(&mut self, ts_ms: Vec<f32>, values: Vec<f64>) {
        self.series.push(SeriesWindow::Raw { ts_ms, values });
    }

    pub fn take_lod_buckets(&mut self) -> Vec<LodBucket> {
        self.lod_pools.pop().unwrap_or_default()
    }

    pub fn append_lod(&mut self, buckets: Vec<LodBucket>) {
        self.series.push(SeriesWindow::Lod { buckets });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryError {
    InvalidWindow,
    InvalidLevel,
}

pub fn select_lod_level(bucket_counts_by_level: &[usize], max_points: u32) -> u8 {
    if bucket_counts_by_level.is_empty() {
        return 0;
    }

    crate::lod::select_lod_level(bucket_counts_by_level, max_points)
}

pub fn validate_window_request(request: &WindowRequest<'_>) -> Result<(), QueryError> {
    if request.t1 < request.t0 {
        return Err(QueryError::InvalidWindow);
    }
    if let Some(level) = request.level {
        if level > MAX_LOD_LEVEL {
            return Err(QueryError::InvalidLevel);
        }
    }
    Ok(())
}

pub fn lod_level_bucket_size(level: u8) -> usize {
    if level == 0 {
        1
    } else {
        lod_bucket_size(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_finest_level_that_fits_budget() {
        let counts = [100, 25, 7, 2, 1];
        assert_eq!(select_lod_level(&counts, 10), 2);
    }

    #[test]
    fn uses_coarsest_level_when_nothing_fits() {
        let counts = [100, 90, 80, 70, 60];
        assert_eq!(select_lod_level(&counts, 50), 7);
    }

    #[test]
    fn level_zero_is_selected_for_exact_raw_limit() {
        let counts = [100, 25, 7, 2, 1];
        assert_eq!(select_lod_level(&counts, 100), 0);
    }

    #[test]
    fn rejects_reversed_window_and_invalid_level() {
        let key = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: Box::<str>::from("x"),
        };
        let reversed = WindowRequest {
            series: std::slice::from_ref(&key),
            t0: 2.0,
            t1: 1.0,
            max_points_per_series: 100,
            level: None,
        };
        assert_eq!(
            validate_window_request(&reversed),
            Err(QueryError::InvalidWindow)
        );

        let invalid_level = WindowRequest {
            t0: 1.0,
            t1: 2.0,
            level: Some(8),
            ..reversed
        };
        assert_eq!(
            validate_window_request(&invalid_level),
            Err(QueryError::InvalidLevel)
        );
    }

    #[test]
    fn output_buffer_is_cleared_and_reuses_capacity() {
        let mut out = WindowData::default();
        out.append_lod(vec![LodBucket {
            start_ms: 0.0,
            min: 1.0,
            max: 2.0,
        }]);
        let old_capacity = out.series.capacity();

        out.prepare(10.0, 3, 2);

        assert_eq!(out.base_ts, 10.0);
        assert_eq!(out.level, 3);
        assert!(out.series.is_empty());
        assert!(out.series.capacity() >= old_capacity);
    }
}
