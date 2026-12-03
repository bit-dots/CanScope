use canscope_app_core::ChartSignalRef;

#[derive(Clone, Debug)]
pub struct LodPoint {
    pub x_ms: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug)]
pub struct SeriesScene {
    pub color: [u8; 4],
    pub lod: Vec<LodPoint>,
    pub raw: Vec<Vec<(f64, f64)>>,
}

#[derive(Clone, Debug)]
pub struct ChartScene {
    pub x_range: (f64, f64),
    pub y_range: (f64, f64),
    pub auto_y_range: (f64, f64),
    pub plot_size: (f32, f32),
    pub series: Vec<SeriesScene>,
    pub signals: Vec<ChartSignalRef>,
    pub revision: u64,
    pub layout_revision: u64,
}
