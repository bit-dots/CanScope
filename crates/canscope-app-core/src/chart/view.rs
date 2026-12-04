use canscope_chartdata::SeriesKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MIN_SPAN_SECS: f64 = 0.001;
pub const MAX_SPAN_SECS: f64 = 10.0 * 24.0 * 60.0 * 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum XView {
    FollowLatest { span_secs: f64, padding_secs: f64 },
    Manual { lo: f64, hi: f64 },
}

impl Default for XView {
    fn default() -> Self {
        Self::FollowLatest {
            span_secs: 60.0,
            padding_secs: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaneMode {
    #[default]
    Overlay,
    Split,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct YOverride(#[serde(with = "series_ranges")] pub BTreeMap<SeriesKey, (f64, f64)>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartViewState {
    pub x: XView,
    pub lanes: LaneMode,
    pub y: YOverride,
    #[serde(default)]
    pub primary_signal: Option<SeriesKey>,
    #[serde(default = "default_y_axis_viewport_width")]
    pub y_axis_viewport_width: f32,
    #[serde(default = "default_true")]
    pub grid_enabled: bool,
    #[serde(default)]
    pub sample_markers: bool,
    #[serde(default = "default_true")]
    pub snap_to_samples: bool,
    #[serde(default = "default_true")]
    pub y_auto_fit: bool,
    pub time_format: super::TimeFormat,
    #[serde(skip)]
    pub paused: bool,
    #[serde(skip)]
    pub cursor: Option<f64>,
    #[serde(skip)]
    pub measurements: Vec<f64>,
    #[serde(skip)]
    pub revision: u64,
}

impl Default for ChartViewState {
    fn default() -> Self {
        Self {
            x: XView::default(),
            lanes: LaneMode::Overlay,
            y: YOverride::default(),
            primary_signal: None,
            y_axis_viewport_width: default_y_axis_viewport_width(),
            grid_enabled: true,
            sample_markers: false,
            snap_to_samples: true,
            y_auto_fit: true,
            time_format: super::TimeFormat::default(),
            paused: false,
            cursor: None,
            measurements: Vec::new(),
            revision: 0,
        }
    }
}

fn default_y_axis_viewport_width() -> f32 {
    56.0
}

fn default_true() -> bool {
    true
}

impl ChartViewState {
    pub fn x_range(&self, latest_secs: f64) -> (f64, f64) {
        match self.x {
            XView::FollowLatest {
                span_secs,
                padding_secs,
            } => follow_range(latest_secs, span_secs, padding_secs),
            XView::Manual { lo, hi } => clamp_range(lo, hi),
        }
    }

    pub(crate) fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }
}

pub fn clamp_range(lo: f64, hi: f64) -> (f64, f64) {
    if !lo.is_finite() || !hi.is_finite() {
        return (0.0, MIN_SPAN_SECS);
    }

    let mut lo = lo.max(0.0);
    let mut span = (hi.max(lo) - lo).clamp(MIN_SPAN_SECS, MAX_SPAN_SECS);
    if lo + span > f64::MAX {
        lo = f64::MAX - span;
        span = f64::MAX - lo;
    }
    (lo, lo + span)
}

pub fn follow_range(latest_secs: f64, span_secs: f64, padding_secs: f64) -> (f64, f64) {
    let latest = if latest_secs.is_finite() {
        latest_secs.max(0.0)
    } else {
        0.0
    };
    let span = clamp_span(span_secs);
    let padding = if padding_secs.is_finite() {
        padding_secs.max(0.0)
    } else {
        0.0
    };
    let hi = (latest + padding).min(f64::MAX);
    let requested_span = (span + padding * 2.0).min(MAX_SPAN_SECS);
    let lo = (hi - requested_span).max(0.0);
    clamp_range(lo, hi)
}

pub fn zoom_range(lo: f64, hi: f64, anchor_frac: f64, factor: f64) -> (f64, f64) {
    let (lo, hi) = clamp_range(lo, hi);
    let span = hi - lo;
    let anchor_frac = finite_fraction(anchor_frac);
    let anchor = lo + span * anchor_frac;
    let factor = valid_factor(factor);
    let next_span = (span * factor).clamp(MIN_SPAN_SECS, MAX_SPAN_SECS);
    let next_lo = anchor - next_span * anchor_frac;
    clamp_range(next_lo, next_lo + next_span)
}

pub fn pan_range(lo: f64, hi: f64, delta_frac: f64) -> (f64, f64) {
    let (lo, hi) = clamp_range(lo, hi);
    let delta = if delta_frac.is_finite() {
        delta_frac * (hi - lo)
    } else {
        0.0
    };
    clamp_range(lo + delta, hi + delta)
}

mod series_ranges {
    use canscope_chartdata::SeriesKey;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S>(
        ranges: &BTreeMap<SeriesKey, (f64, f64)>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        ranges.iter().collect::<Vec<_>>().serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<BTreeMap<SeriesKey, (f64, f64)>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Vec::<(SeriesKey, (f64, f64))>::deserialize(deserializer)
            .map(IntoIterator::into_iter)
            .map(Iterator::collect)
    }
}

pub fn zoom_y(range: (f64, f64), anchor_frac: f64, factor: f64) -> (f64, f64) {
    let (lo, hi) = valid_y_range(range);
    let span = hi - lo;
    let anchor_frac = finite_fraction(anchor_frac);
    let anchor = lo + span * anchor_frac;
    let next_span = span * valid_factor(factor);
    if !next_span.is_finite() || next_span <= 0.0 {
        return (lo, hi);
    }
    finite_y_range(
        anchor - next_span * anchor_frac,
        anchor + next_span * (1.0 - anchor_frac),
        (lo, hi),
    )
}

pub fn pan_y(range: (f64, f64), delta_frac: f64) -> (f64, f64) {
    let (lo, hi) = valid_y_range(range);
    let delta = if delta_frac.is_finite() {
        -delta_frac * (hi - lo)
    } else {
        0.0
    };
    finite_y_range(lo + delta, hi + delta, (lo, hi))
}

pub fn clamp_span(span_secs: f64) -> f64 {
    if span_secs.is_finite() {
        span_secs.clamp(MIN_SPAN_SECS, MAX_SPAN_SECS)
    } else {
        60.0
    }
}

fn valid_factor(factor: f64) -> f64 {
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

fn finite_fraction(fraction: f64) -> f64 {
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

fn valid_y_range(range: (f64, f64)) -> (f64, f64) {
    if !range.0.is_finite() || !range.1.is_finite() {
        return (0.0, 1.0);
    }
    let (lo, hi) = if range.0 <= range.1 {
        range
    } else {
        (range.1, range.0)
    };
    if lo == hi {
        let half_span = lo.abs().max(1.0) * 0.000_001;
        let lower = lo - half_span;
        let upper = hi + half_span;
        if lower.is_finite() && upper.is_finite() && lower < upper {
            return (lower, upper);
        }
        if lower.is_finite() {
            return (lower, hi);
        }
        if upper.is_finite() {
            return (lo, upper);
        }
        return (0.0, 1.0);
    }
    (lo, hi)
}

fn finite_y_range(lo: f64, hi: f64, fallback: (f64, f64)) -> (f64, f64) {
    if lo.is_finite() && hi.is_finite() && lo < hi {
        (lo, hi)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_range_enforces_time_domain_and_span_limits() {
        assert_eq!(clamp_range(-2.0, 3.0), (0.0, 3.0));
        assert_eq!(clamp_range(4.0, 4.0), (4.0, 4.0 + MIN_SPAN_SECS));
        assert_eq!(clamp_range(0.0, f64::INFINITY), (0.0, MIN_SPAN_SECS));
        assert_eq!(clamp_range(0.0, MAX_SPAN_SECS * 2.0), (0.0, MAX_SPAN_SECS));
    }

    #[test]
    fn clamp_span_preserves_valid_span_and_bounds_invalid_values() {
        assert_eq!(clamp_span(30.0), 30.0);
        assert_eq!(clamp_span(0.0), MIN_SPAN_SECS);
        assert_eq!(clamp_span(MAX_SPAN_SECS * 2.0), MAX_SPAN_SECS);
        assert_eq!(clamp_span(f64::NAN), 60.0);
    }

    #[test]
    fn follow_range_tracks_latest_and_clamps_at_zero() {
        assert_eq!(follow_range(120.0, 60.0, 5.0), (55.0, 125.0));
        assert_eq!(follow_range(10.0, 60.0, 0.0), (0.0, 10.0));
    }

    #[test]
    fn zoom_range_keeps_anchor_fraction_when_not_clamped() {
        let zoomed = zoom_range(10.0, 20.0, 0.25, 0.5);
        assert!((zoomed.0 - 11.25).abs() < 1e-10);
        assert!((zoomed.1 - 16.25).abs() < 1e-10);
        assert!((zoomed.0 + (zoomed.1 - zoomed.0) * 0.25 - 12.5).abs() < 1e-10);
    }

    #[test]
    fn pan_range_moves_and_respects_zero_time() {
        assert_eq!(pan_range(10.0, 20.0, 0.5), (15.0, 25.0));
        assert_eq!(pan_range(0.0, 10.0, -0.5), (0.0, 5.0));
    }

    #[test]
    fn y_operations_handle_reversed_and_degenerate_ranges() {
        assert_eq!(zoom_y((10.0, 0.0), 0.5, 0.5), (2.5, 7.5));
        assert_eq!(pan_y((0.0, 10.0), -0.5), (5.0, 15.0));
        let (lo, hi) = pan_y((3.0, 3.0), 1.0);
        assert!(lo.is_finite() && hi.is_finite() && lo < hi);
    }

    #[test]
    fn view_state_serialization_omits_transient_interaction_state() {
        let mut view = ChartViewState::default();
        view.cursor = Some(12.0);
        view.measurements.push(3.0);
        view.revision = 9;
        view.primary_signal = Some(SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "test".into(),
        });
        view.grid_enabled = false;
        view.sample_markers = true;
        view.snap_to_samples = false;
        view.y_auto_fit = false;
        view.y_axis_viewport_width = 120.0;
        let json = serde_json::to_string(&view).unwrap();
        let restored: ChartViewState = serde_json::from_str(&json).unwrap();
        assert!(!restored.paused);
        assert_eq!(restored.cursor, None);
        assert!(restored.measurements.is_empty());
        assert_eq!(restored.revision, 0);
        assert_eq!(restored.primary_signal, view.primary_signal);
        assert_eq!(restored.x, view.x);
        assert_eq!(restored.grid_enabled, view.grid_enabled);
        assert_eq!(restored.sample_markers, view.sample_markers);
        assert_eq!(restored.snap_to_samples, view.snap_to_samples);
        assert_eq!(restored.y_auto_fit, view.y_auto_fit);
        assert_eq!(restored.y_axis_viewport_width, view.y_axis_viewport_width);

        let mut legacy_json = serde_json::to_value(view).unwrap();
        let legacy_object = legacy_json.as_object_mut().unwrap();
        legacy_object.remove("primary_signal");
        legacy_object.remove("grid_enabled");
        legacy_object.remove("sample_markers");
        legacy_object.remove("snap_to_samples");
        legacy_object.remove("y_auto_fit");
        legacy_object.remove("y_axis_viewport_width");
        let legacy: ChartViewState = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(legacy.primary_signal, None);
        assert!(legacy.grid_enabled);
        assert!(!legacy.sample_markers);
        assert!(legacy.snap_to_samples);
        assert!(legacy.y_auto_fit);
        assert_eq!(legacy.y_axis_viewport_width, 56.0);
    }
}
