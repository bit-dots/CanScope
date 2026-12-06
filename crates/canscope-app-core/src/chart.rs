mod time;
mod view;

use canscope_chartdata::SeriesKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub use time::{
    TimeFormat, format_axis_tick, format_chart_axis_boundary, format_chart_axis_context,
    format_chart_axis_tick, format_chart_axis_unit, format_chart_time, format_time,
};
pub use view::{
    ChartViewState, LaneMode, MAX_SPAN_SECS, MIN_SPAN_SECS, XView, YOverride, clamp_range,
    clamp_span, follow_range, pan_range, pan_y, zoom_range, zoom_y,
};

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
    pub view: ChartViewState,
}

impl Default for ChartWindowState {
    fn default() -> Self {
        Self {
            signals: Vec::new(),
            visible: BTreeSet::new(),
            view: ChartViewState::default(),
        }
    }
}
