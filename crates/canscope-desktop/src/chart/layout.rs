use canscope_app_core::{
    LaneMode, PlaylistEntrySnapshot, TimeFormat, format_chart_axis_boundary,
    format_chart_axis_context, format_chart_axis_tick, format_chart_axis_unit,
};
use canscope_chartdata::SeriesKey;
use egui::{Align2, Rect, Ui};

use crate::theme::mono_font;

pub const Y_AXIS_WIDTH: f32 = 56.0;
pub const LANE_GAP: f32 = 6.0;
pub const MIN_LANE_HEIGHT: f32 = 80.0;
const X_AXIS_MIN_LABEL_SPACE: f32 = 70.0;
const X_AXIS_TICK_INCREMENTS: &[f64] = &[
    0.001,
    0.002,
    0.005,
    0.01,
    0.02,
    0.05,
    0.1,
    0.2,
    0.5,
    1.0,
    2.0,
    5.0,
    10.0,
    15.0,
    30.0,
    60.0,
    120.0,
    300.0,
    600.0,
    900.0,
    1_800.0,
    3_600.0,
    7_200.0,
    10_800.0,
    21_600.0,
    43_200.0,
    86_400.0,
    172_800.0,
    432_000.0,
    604_800.0,
    1_209_600.0,
    2_592_000.0,
    7_776_000.0,
    15_552_000.0,
    31_536_000.0,
];

#[derive(Clone, Debug, PartialEq)]
pub struct LaneRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub key: SeriesKey,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneLayout {
    pub plot: (f32, f32, f32, f32),
    pub y_axis: (f32, f32, f32, f32),
    pub lanes: Vec<LaneRect>,
    pub scroll_offset: f32,
    pub content_height: f32,
    pub max_scroll: f32,
}

#[cfg(test)]
pub fn compute_lanes(
    area: (f32, f32, f32, f32),
    visible: &[SeriesKey],
    mode: LaneMode,
    scroll_offset: f32,
) -> LaneLayout {
    compute_lanes_with_axis_width(area, visible, mode, scroll_offset, Y_AXIS_WIDTH)
}

pub fn compute_lanes_with_axis_width(
    area: (f32, f32, f32, f32),
    visible: &[SeriesKey],
    mode: LaneMode,
    scroll_offset: f32,
    axis_width: f32,
) -> LaneLayout {
    let (x, y, width, height) = area;
    let width = width.max(0.0);
    let height = height.max(0.0);
    let axis_width = if axis_width.is_finite() {
        axis_width.clamp(40.0, 160.0)
    } else {
        Y_AXIS_WIDTH
    };
    let plot_width = (width - axis_width).max(0.0);
    let plot = (x, y, plot_width, height);
    let y_axis = (x + plot_width, y, width.min(axis_width), height);

    if mode == LaneMode::Overlay {
        return LaneLayout {
            plot,
            y_axis,
            lanes: visible
                .first()
                .map(|key| {
                    vec![LaneRect {
                        x: plot.0,
                        y: plot.1,
                        w: plot.2,
                        h: plot.3,
                        key: key.clone(),
                    }]
                })
                .unwrap_or_default(),
            scroll_offset: 0.0,
            content_height: height,
            max_scroll: 0.0,
        };
    }

    let count = visible.len();
    if count == 0 {
        return LaneLayout {
            plot,
            y_axis,
            lanes: Vec::new(),
            scroll_offset: 0.0,
            content_height: height,
            max_scroll: 0.0,
        };
    }

    let gaps = LANE_GAP * count.saturating_sub(1) as f32;
    let lane_height = ((height - gaps) / count as f32).max(MIN_LANE_HEIGHT);
    let content_height = lane_height * count as f32 + gaps;
    let max_scroll = (content_height - height).max(0.0);
    let scroll_offset = if scroll_offset.is_finite() {
        scroll_offset.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let lanes = visible
        .iter()
        .enumerate()
        .filter_map(|(index, key)| {
            let lane_y = plot.1 + index as f32 * (lane_height + LANE_GAP) - scroll_offset;
            (lane_y + lane_height > plot.1 && lane_y < plot.1 + plot.3).then(|| LaneRect {
                x: plot.0,
                y: lane_y,
                w: plot.2,
                h: lane_height,
                key: key.clone(),
            })
        })
        .collect();

    LaneLayout {
        plot,
        y_axis,
        lanes,
        scroll_offset,
        content_height,
        max_scroll,
    }
}

pub fn map_x(value: f64, range: (f64, f64), left: f32, width: f32) -> f32 {
    let span = (range.1 - range.0).max(f64::EPSILON);
    left + ((value - range.0) / span * width as f64) as f32
}

pub fn map_y(value: f64, range: (f64, f64), bottom: f32, height: f32) -> f32 {
    let span = (range.1 - range.0).max(f64::EPSILON);
    bottom - ((value - range.0) / span * height as f64) as f32
}

pub fn draw_x_grid(
    ui: &Ui,
    plot: Rect,
    x_range: (f64, f64),
    time_format: TimeFormat,
    grid_enabled: bool,
    playlist: &[PlaylistEntrySnapshot],
) {
    let palette = crate::theme::palette(ui.ctx());
    let range_secs = (x_range.0 / 1000.0, x_range.1 / 1000.0);
    let painter = ui.painter();
    let font = mono_font(10.0, 400);
    let axis = x_axis_ticks(range_secs, plot.width(), time_format, playlist, &|label| {
        painter
            .layout_no_wrap(label.to_owned(), font.clone(), palette.text_muted)
            .size()
            .x
    });
    let boundary_labels = visible_x_axis_boundary_labels(
        &axis.boundaries,
        range_secs,
        plot,
        axis.context_width,
        axis.unit_width,
    );
    let labels = visible_x_axis_labels(
        &axis.ticks,
        range_secs,
        plot,
        axis.context_width,
        axis.unit_width,
        &boundary_labels,
    );
    let grid = egui::Stroke::new(1.0, palette.border.gamma_multiply(0.55));
    for tick in &axis.ticks {
        let x = map_x(tick.seconds, range_secs, plot.left(), plot.width());
        if grid_enabled {
            painter.line_segment(
                [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
                grid,
            );
        }
    }
    if !axis.context.is_empty() {
        painter.text(
            egui::pos2(plot.left() + 3.0, plot.bottom() + 4.0),
            Align2::LEFT_TOP,
            axis.context,
            font.clone(),
            palette.text_muted,
        );
    }
    if !axis.unit.is_empty() {
        painter.text(
            egui::pos2(plot.right() - 3.0, plot.bottom() + 4.0),
            Align2::RIGHT_TOP,
            axis.unit,
            font.clone(),
            palette.text_muted,
        );
    }
    for (x, label) in labels {
        painter.text(
            egui::pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            label,
            font.clone(),
            palette.text_muted,
        );
    }
    for (x, label, width) in boundary_labels {
        let label_rect = Rect::from_min_size(
            egui::pos2(x - width / 2.0, plot.bottom() + 2.0),
            egui::vec2(width, 16.0),
        );
        painter.rect_filled(label_rect, 0.0, palette.bg_primary);
        painter.text(
            egui::pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            label,
            font.clone(),
            palette.text_muted,
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
struct XAxisTick {
    seconds: f64,
    label: String,
    label_width: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct XAxisBoundary {
    seconds: f64,
    label: String,
    label_width: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct XAxisLayout {
    ticks: Vec<XAxisTick>,
    context: String,
    context_width: f32,
    unit: String,
    unit_width: f32,
    boundaries: Vec<XAxisBoundary>,
}

fn visible_x_axis_labels<'a>(
    ticks: &'a [XAxisTick],
    range: (f64, f64),
    plot: Rect,
    context_width: f32,
    unit_width: f32,
    boundary_labels: &[(f32, &str, f32)],
) -> Vec<(f32, &'a str)> {
    const EDGE_GAP: f32 = 12.0;
    const LABEL_GAP: f32 = 12.0;

    let mut previous_label_right = plot.left() + context_width;
    ticks
        .iter()
        .filter_map(|tick| {
            let x = map_x(tick.seconds, range, plot.left(), plot.width());
            let label_left = x - tick.label_width / 2.0;
            let label_right = x + tick.label_width / 2.0;
            let overlaps_boundary = boundary_labels.iter().any(|(boundary_x, _, width)| {
                label_left < boundary_x + width / 2.0 + LABEL_GAP / 2.0
                    && label_right > boundary_x - width / 2.0 - LABEL_GAP / 2.0
            });
            if label_left >= previous_label_right + LABEL_GAP
                && label_right <= plot.right() - unit_width - EDGE_GAP
                && !overlaps_boundary
            {
                previous_label_right = label_right;
                Some((x, tick.label.as_str()))
            } else {
                None
            }
        })
        .collect()
}

fn visible_x_axis_boundary_labels<'a>(
    boundaries: &'a [XAxisBoundary],
    range: (f64, f64),
    plot: Rect,
    context_width: f32,
    unit_width: f32,
) -> Vec<(f32, &'a str, f32)> {
    const EDGE_GAP: f32 = 12.0;
    const LABEL_GAP: f32 = 6.0;

    let mut previous_label_right = plot.left() + context_width;
    boundaries
        .iter()
        .filter_map(|boundary| {
            let x = map_x(boundary.seconds, range, plot.left(), plot.width());
            let label_left = x - boundary.label_width / 2.0;
            let label_right = x + boundary.label_width / 2.0;
            if label_left >= previous_label_right + LABEL_GAP
                && label_right <= plot.right() - unit_width - EDGE_GAP
            {
                previous_label_right = label_right;
                Some((x, boundary.label.as_str(), boundary.label_width))
            } else {
                None
            }
        })
        .collect()
}

fn x_axis_ticks(
    range: (f64, f64),
    axis_width: f32,
    time_format: TimeFormat,
    playlist: &[PlaylistEntrySnapshot],
    measure_label: &impl Fn(&str) -> f32,
) -> XAxisLayout {
    let span = range.1 - range.0;
    if !range.0.is_finite()
        || !range.1.is_finite()
        || !span.is_finite()
        || span <= 0.0
        || !axis_width.is_finite()
        || axis_width <= 0.0
    {
        return XAxisLayout::default();
    }

    let Some(max_step_index) = X_AXIS_TICK_INCREMENTS
        .iter()
        .rposition(|step| *step <= span)
    else {
        return XAxisLayout::default();
    };
    let target_step = span * X_AXIS_MIN_LABEL_SPACE as f64 / axis_width as f64;
    let preferred_step_index = X_AXIS_TICK_INCREMENTS
        .iter()
        .position(|step| *step >= target_step)
        .unwrap_or(max_step_index)
        .min(max_step_index);

    for step in &X_AXIS_TICK_INCREMENTS[preferred_step_index..=max_step_index] {
        let axis = make_x_axis_layout(range, *step, time_format, playlist, measure_label);
        if axis.ticks.is_empty() {
            continue;
        }
        let widest_label = axis
            .ticks
            .iter()
            .map(|tick| tick.label_width)
            .fold(0.0_f32, f32::max);
        let tick_spacing = (*step / span) as f32 * axis_width;
        if tick_spacing >= X_AXIS_MIN_LABEL_SPACE.max(widest_label + 12.0) {
            return axis;
        }
    }

    let step = X_AXIS_TICK_INCREMENTS[max_step_index];
    make_x_axis_layout(range, step, time_format, playlist, measure_label)
}

fn make_x_axis_layout(
    range: (f64, f64),
    step: f64,
    time_format: TimeFormat,
    playlist: &[PlaylistEntrySnapshot],
    measure_label: &impl Fn(&str) -> f32,
) -> XAxisLayout {
    let first_index = (range.0 / step - 1e-10).ceil();
    let last_index = (range.1 / step + 1e-10).floor();
    if last_index < first_index {
        return XAxisLayout::default();
    }
    let precision = x_axis_tick_precision(step);
    let scale = 10_f64.powi(precision as i32);
    let tick_count = ((last_index - first_index + 1.0).min(256.0)) as usize;
    let ticks = (0..tick_count)
        .map(|index| {
            let seconds = ((first_index + index as f64) * step * scale).round() / scale;
            let label = format_chart_axis_tick(seconds, time_format, step, playlist);
            let label_width = measure_label(&label);
            XAxisTick {
                seconds,
                label,
                label_width,
            }
        })
        .collect::<Vec<_>>();
    let context = ticks.first().map_or_else(String::new, |tick| {
        format_chart_axis_context(tick.seconds, time_format, step, playlist)
    });
    let context_width = if context.is_empty() {
        0.0
    } else {
        measure_label(&context) + 6.0
    };
    let unit = format_chart_axis_unit(step);
    let unit_width = measure_label(&unit) + 8.0;
    let mut boundaries: Vec<XAxisBoundary> = ticks
        .windows(2)
        .filter_map(|pair| {
            let [previous, tick] = pair else {
                return None;
            };
            format_chart_axis_boundary(tick.seconds, previous.seconds, time_format, step, playlist)
                .map(|label| XAxisBoundary {
                    seconds: tick.seconds,
                    label_width: measure_label(&label) + 6.0,
                    label,
                })
        })
        .collect();
    if let Some(first_tick) = ticks.first()
        && let Some(label) = format_chart_axis_boundary(
            first_tick.seconds,
            first_tick.seconds - step,
            time_format,
            step,
            playlist,
        )
    {
        boundaries.insert(
            0,
            XAxisBoundary {
                seconds: first_tick.seconds,
                label_width: measure_label(&label) + 6.0,
                label,
            },
        );
    }

    XAxisLayout {
        ticks,
        context,
        context_width,
        unit,
        unit_width,
        boundaries,
    }
}

fn x_axis_tick_precision(step: f64) -> usize {
    step.to_string()
        .split_once('.')
        .map_or(0, |(_, fractional)| fractional.trim_end_matches('0').len())
}

pub fn draw_lane_grid(
    ui: &Ui,
    plot: Rect,
    y_axis: Rect,
    plot_viewport: Rect,
    axis_viewport: Rect,
    y_range: (f64, f64),
    grid_enabled: bool,
    hide_bottom_tick_label: bool,
    hide_top_gridline: bool,
    hide_bottom_gridline: bool,
) {
    let palette = crate::theme::palette(ui.ctx());
    let grid = egui::Stroke::new(1.0, palette.border.gamma_multiply(0.55));
    let plot_painter = ui.painter().with_clip_rect(plot_viewport);
    let axis_painter = ui.painter().with_clip_rect(axis_viewport);
    let tick_divisions = y_tick_divisions(plot.height());
    for index in 0..=tick_divisions {
        let fraction = index as f32 / tick_divisions as f32;
        let y = plot.bottom() - plot.height() * fraction;
        let is_bottom_boundary = index == 0;
        let is_top_boundary = index == tick_divisions;
        let hide_gridline =
            (is_bottom_boundary && hide_bottom_gridline) || (is_top_boundary && hide_top_gridline);
        if grid_enabled && !hide_gridline {
            plot_painter.line_segment(
                [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
                grid,
            );
        }
        let value = y_range.0 + (y_range.1 - y_range.0) * fraction as f64;
        if !(hide_bottom_tick_label && index == 0) {
            axis_painter.text(
                egui::pos2(y_axis.left() + 6.0, y),
                Align2::LEFT_CENTER,
                format!("{value:.1}"),
                mono_font(10.0, 400),
                palette.text_muted,
            );
        }
    }
}

pub fn draw_lane_separators(ui: &Ui, plot: Rect, lanes: &[LaneRect]) {
    let palette = crate::theme::palette(ui.ctx());
    let stroke = egui::Stroke::new(1.5, palette.border);
    let painter = ui.painter().with_clip_rect(plot);

    for pair in lanes.windows(2) {
        let upper_bottom = pair[0].y + pair[0].h;
        let lower_top = pair[1].y;
        if lower_top > upper_bottom {
            let y = upper_bottom + (lower_top - upper_bottom) * 0.5;
            painter.hline(plot.x_range(), y, stroke);
        }
    }
}

pub(super) fn y_axis_boundary_labels_overlap(
    upper: &LaneRect,
    lower: &LaneRect,
    label_height: f32,
) -> bool {
    lower.y - (upper.y + upper.h) < label_height
}

fn y_tick_divisions(lane_height: f32) -> usize {
    if lane_height < 72.0 { 2 } else { 4 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_chartdata::SeriesKey;

    fn keys(count: usize) -> Vec<SeriesKey> {
        (0..count)
            .map(|index| SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: format!("signal-{index}").into(),
            })
            .collect()
    }

    #[test]
    fn overlay_uses_one_lane_and_keeps_the_axis_column() {
        let visible = keys(3);
        let layout = compute_lanes(
            (10.0, 20.0, 400.0, 180.0),
            &visible,
            LaneMode::Overlay,
            50.0,
        );

        assert_eq!(layout.plot, (10.0, 20.0, 344.0, 180.0));
        assert_eq!(layout.y_axis, (354.0, 20.0, Y_AXIS_WIDTH, 180.0));
        assert_eq!(layout.lanes.len(), 1);
        assert_eq!(layout.lanes[0].key, visible[0]);
        assert_eq!(layout.scroll_offset, 0.0);
    }

    #[test]
    fn adjacent_lane_grids_share_one_separator_line() {
        let context = egui::Context::default();
        let lane_keys = keys(2);
        let lanes = [
            LaneRect {
                x: 10.0,
                y: 20.0,
                w: 200.0,
                h: 80.0,
                key: lane_keys[0].clone(),
            },
            LaneRect {
                x: 10.0,
                y: 106.0,
                w: 200.0,
                h: 80.0,
                key: lane_keys[1].clone(),
            },
        ];
        let plot = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 166.0));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_lane_grid(
                ui,
                Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 80.0)),
                Rect::from_min_size(egui::pos2(210.0, 20.0), egui::vec2(56.0, 80.0)),
                plot,
                Rect::from_min_size(egui::pos2(210.0, 20.0), egui::vec2(56.0, 166.0)),
                (0.0, 1.0),
                true,
                false,
                false,
                true,
            );
            draw_lane_grid(
                ui,
                Rect::from_min_size(egui::pos2(10.0, 106.0), egui::vec2(200.0, 80.0)),
                Rect::from_min_size(egui::pos2(210.0, 106.0), egui::vec2(56.0, 80.0)),
                plot,
                Rect::from_min_size(egui::pos2(210.0, 20.0), egui::vec2(56.0, 166.0)),
                (0.0, 1.0),
                true,
                false,
                true,
                false,
            );
            draw_lane_separators(ui, plot, &lanes);
        });

        let boundary_lines: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, stroke }
                    if [100.0, 103.0, 106.0].contains(&points[0].y) =>
                {
                    Some((points[0].y, *stroke))
                }
                _ => None,
            })
            .collect();
        output.textures_delta.clear();

        assert_eq!(boundary_lines.len(), 1);
        assert_eq!(boundary_lines[0].0, 103.0);
        assert_eq!(boundary_lines[0].1.width, 1.5);
        assert_eq!(
            boundary_lines[0].1.color,
            crate::theme::palette(&context).border
        );
    }

    #[test]
    fn axis_width_changes_the_plot_viewport() {
        let visible = keys(1);
        let layout = compute_lanes_with_axis_width(
            (10.0, 20.0, 400.0, 180.0),
            &visible,
            LaneMode::Overlay,
            0.0,
            120.0,
        );

        assert_eq!(layout.plot, (10.0, 20.0, 280.0, 180.0));
        assert_eq!(layout.y_axis, (290.0, 20.0, 120.0, 180.0));
    }

    #[test]
    fn split_lanes_are_virtualized_and_scroll_offset_is_clamped() {
        let visible = keys(5);
        let layout = compute_lanes(
            (0.0, 10.0, 400.0, 100.0),
            &visible,
            LaneMode::Split,
            10_000.0,
        );

        assert_eq!(layout.scroll_offset, layout.max_scroll);
        assert!(layout.lanes.len() < visible.len());
        assert!(layout.lanes.iter().all(|lane| {
            lane.y + lane.h > layout.plot.1
                && lane.y < layout.plot.1 + layout.plot.3
                && lane.h >= MIN_LANE_HEIGHT
        }));
        assert!(
            layout
                .lanes
                .windows(2)
                .all(|lanes| { lanes[1].y >= lanes[0].y + lanes[0].h + LANE_GAP })
        );
    }

    #[test]
    fn split_lanes_fill_viewport_when_minimum_height_fits() {
        let visible = keys(2);
        let layout = compute_lanes((0.0, 10.0, 400.0, 200.0), &visible, LaneMode::Split, 0.0);

        assert_eq!(layout.lanes.len(), 2);
        assert_eq!(layout.max_scroll, 0.0);
        assert_eq!(layout.lanes[0].h, 97.0);
        assert_eq!(layout.lanes[1].y, layout.lanes[0].y + 97.0 + LANE_GAP);
    }

    #[test]
    fn split_lanes_keep_minimum_height_and_scroll_when_viewport_is_too_short() {
        let visible = keys(2);
        let layout = compute_lanes((0.0, 10.0, 400.0, 160.0), &visible, LaneMode::Split, 0.0);

        assert_eq!(layout.lanes.len(), 2);
        assert_eq!(layout.lanes[0].h, MIN_LANE_HEIGHT);
        assert_eq!(
            layout.lanes[1].y,
            layout.lanes[0].y + MIN_LANE_HEIGHT + LANE_GAP
        );
        assert_eq!(layout.max_scroll, 6.0);
    }

    #[test]
    fn x_mapping_covers_plot_edges() {
        assert_eq!(map_x(10.0, (10.0, 20.0), 50.0, 500.0), 50.0);
        assert_eq!(map_x(20.0, (10.0, 20.0), 50.0, 500.0), 550.0);
    }

    #[test]
    fn x_axis_ticks_adapt_to_range_and_width_and_stay_aligned() {
        let measure = |label: &str| label.len() as f32 * 6.0;
        let narrow = x_axis_ticks((1.0, 11.0), 250.0, TimeFormat::RelativeSecs, &[], &measure);
        let wide = x_axis_ticks((1.0, 11.0), 1000.0, TimeFormat::RelativeSecs, &[], &measure);

        assert_eq!(
            narrow
                .ticks
                .iter()
                .map(|tick| tick.seconds)
                .collect::<Vec<_>>(),
            vec![5.0, 10.0]
        );
        assert_eq!(
            wide.ticks
                .iter()
                .map(|tick| tick.seconds)
                .collect::<Vec<_>>(),
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0]
        );
    }

    #[test]
    fn x_axis_ticks_adjust_interval_for_long_labels_and_subsecond_precision() {
        let measure = |label: &str| label.len() as f32 * 6.0;
        let clock = x_axis_ticks((0.0, 60.0), 300.0, TimeFormat::Absolute, &[], &measure);
        let milliseconds = x_axis_ticks(
            (0.001, 0.01),
            700.0,
            TimeFormat::RelativeDays,
            &[],
            &measure,
        );
        let relative_seconds = x_axis_ticks(
            (0.001, 0.01),
            700.0,
            TimeFormat::RelativeSecs,
            &[],
            &measure,
        );

        assert_eq!(
            clock
                .ticks
                .iter()
                .map(|tick| tick.seconds)
                .collect::<Vec<_>>(),
            vec![0.0, 15.0, 30.0, 45.0, 60.0]
        );
        assert_eq!(
            milliseconds
                .ticks
                .iter()
                .map(|tick| tick.label.as_str())
                .collect::<Vec<_>>(),
            vec![
                "001.000", "002.000", "003.000", "004.000", "005.000", "006.000", "007.000",
                "008.000", "009.000", "010.000",
            ]
        );
        assert_eq!(
            relative_seconds
                .ticks
                .iter()
                .map(|tick| tick.label.as_str())
                .collect::<Vec<_>>(),
            vec![
                "001.000", "002.000", "003.000", "004.000", "005.000", "006.000", "007.000",
                "008.000", "009.000", "010.000"
            ]
        );
    }

    #[test]
    fn x_axis_labels_skip_collisions_and_both_axis_edges() {
        let plot = Rect::from_min_size(egui::pos2(100.0, 20.0), egui::vec2(100.0, 40.0));
        let ticks = [
            XAxisTick {
                seconds: 0.0,
                label: "left edge".to_owned(),
                label_width: 20.0,
            },
            XAxisTick {
                seconds: 3.0,
                label: "first".to_owned(),
                label_width: 20.0,
            },
            XAxisTick {
                seconds: 4.5,
                label: "overlap".to_owned(),
                label_width: 30.0,
            },
            XAxisTick {
                seconds: 7.0,
                label: "second".to_owned(),
                label_width: 20.0,
            },
            XAxisTick {
                seconds: 10.0,
                label: "right edge".to_owned(),
                label_width: 20.0,
            },
        ];

        assert_eq!(
            visible_x_axis_labels(&ticks, (0.0, 10.0), plot, 0.0, 0.0, &[]),
            vec![(130.0, "first"), (170.0, "second")]
        );
        assert_eq!(
            visible_x_axis_labels(&ticks, (0.0, 10.0), plot, 20.0, 0.0, &[]),
            vec![(170.0, "second")]
        );
    }

    #[test]
    fn x_axis_boundary_labels_replace_overlapping_ticks_and_respect_unit_space() {
        let plot = Rect::from_min_size(egui::pos2(100.0, 20.0), egui::vec2(200.0, 40.0));
        let ticks = [
            XAxisTick {
                seconds: 2.0,
                label: "before".to_owned(),
                label_width: 20.0,
            },
            XAxisTick {
                seconds: 5.0,
                label: "tick".to_owned(),
                label_width: 20.0,
            },
            XAxisTick {
                seconds: 8.5,
                label: "near unit".to_owned(),
                label_width: 20.0,
            },
        ];
        let boundaries = [(200.0, "boundary", 36.0)];

        assert_eq!(
            visible_x_axis_labels(&ticks, (0.0, 10.0), plot, 0.0, 30.0, &boundaries),
            vec![(140.0, "before")]
        );
    }

    #[test]
    fn x_axis_context_uses_the_same_generated_ticks_and_interval() {
        let measure = |label: &str| label.len() as f32 * 6.0;
        let axis = make_x_axis_layout(
            (86_400.0, 97_200.0),
            3_600.0,
            TimeFormat::RelativeDays,
            &[],
            &measure,
        );
        let first_tick = axis.ticks.first().unwrap().seconds;

        assert_eq!(axis.context, "1:");
        assert_eq!(
            axis.context,
            format_chart_axis_context(first_tick, TimeFormat::RelativeDays, 3_600.0, &[])
        );
    }

    #[test]
    fn x_axis_boundary_labels_come_from_context_changes_in_shared_ticks() {
        let measure = |label: &str| label.len() as f32 * 6.0;
        let axis = make_x_axis_layout((59.0, 61.0), 1.0, TimeFormat::RelativeSecs, &[], &measure);

        assert_eq!(axis.unit, "[s]");
        assert_eq!(
            axis.boundaries
                .iter()
                .map(|boundary| (boundary.seconds, boundary.label.as_str()))
                .collect::<Vec<_>>(),
            vec![(60.0, "1m:00.000")]
        );
    }

    #[test]
    fn y_mapping_inverts_lower_and_upper_values() {
        assert_eq!(map_y(-5.0, (-5.0, 5.0), 300.0, 200.0), 300.0);
        assert_eq!(map_y(5.0, (-5.0, 5.0), 300.0, 200.0), 100.0);
    }

    #[test]
    fn short_lanes_use_fewer_y_ticks() {
        assert_eq!(y_tick_divisions(48.0), 2);
        assert_eq!(y_tick_divisions(72.0), 4);
    }

    #[test]
    fn adjacent_lane_axis_labels_only_suppress_when_they_overlap() {
        let upper = LaneRect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 100.0,
            key: keys(1).remove(0),
        };
        let mut lower = upper.clone();
        lower.y = 106.0;
        assert!(y_axis_boundary_labels_overlap(&upper, &lower, 12.0));

        lower.y = 114.0;
        assert!(!y_axis_boundary_labels_overlap(&upper, &lower, 12.0));
    }
}
