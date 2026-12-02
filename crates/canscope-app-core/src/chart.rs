use std::collections::BTreeSet;

use canscope_chartdata::SeriesKey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartSignalRef {
    pub key: SeriesKey,
    pub name: String,
    pub unit: String,
    pub color: [u8; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartWindowState {
    pub signals: Vec<ChartSignalRef>,
    pub visible: BTreeSet<SeriesKey>,
    pub follow_span_secs: f64,
    pub y_range: Option<(f64, f64)>,
}

impl Default for ChartWindowState {
    fn default() -> Self {
        Self {
            signals: Vec::new(),
            visible: BTreeSet::new(),
            follow_span_secs: 60.0,
            y_range: None,
        }
    }
}
