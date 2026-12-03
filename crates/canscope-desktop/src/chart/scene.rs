use std::sync::Arc;

use canscope_chartdata::SeriesKey;

#[derive(Clone, Debug)]
pub struct LodPoint {
    pub x_ms: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug)]
pub struct SeriesScene {
    pub key: SeriesKey,
    pub color: [u8; 4],
    pub auto_y_range: (f64, f64),
    pub y_range: (f64, f64),
    pub lod: Arc<[LodPoint]>,
    pub raw: Arc<[Vec<(f64, f64)>]>,
}

#[derive(Clone, Debug)]
pub struct LaneScene {
    pub key: SeriesKey,
    pub y_range: (f64, f64),
    pub series: Vec<SeriesScene>,
}

#[derive(Clone, Debug)]
pub struct ChartScene {
    pub x_range: (f64, f64),
    pub plot_size: (f32, f32),
    pub lanes: Vec<LaneScene>,
    pub revision: u64,
    pub layout_revision: u64,
}
