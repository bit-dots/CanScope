use canscope_app_core::{LaneMode, TimeFormat, format_axis_tick};
use canscope_chartdata::SeriesKey;
use egui::{Align2, Rect, Ui};

use crate::theme::{BORDER, TEXT_MUTED, mono_font};

pub const Y_AXIS_WIDTH: f32 = 56.0;
pub const LANE_GAP: f32 = 6.0;
pub const MIN_LANE_HEIGHT: f32 = 48.0;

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
) {
    let grid = egui::Stroke::new(1.0, BORDER.gamma_multiply(0.55));
    for index in 0..=5 {
        let fraction = index as f32 / 5.0;
        let x = plot.left() + plot.width() * fraction;
        if grid_enabled {
            ui.painter().line_segment(
                [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
                grid,
            );
        }
        let seconds = x_range.0 + (x_range.1 - x_range.0) * fraction as f64;
        ui.painter().text(
            egui::pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            format_axis_tick(seconds / 1000.0, time_format, None),
            mono_font(10.0, 400),
            TEXT_MUTED,
        );
    }
}

pub fn draw_lane_grid(
    ui: &Ui,
    plot: Rect,
    y_axis: Rect,
    plot_viewport: Rect,
    axis_viewport: Rect,
    y_range: (f64, f64),
    grid_enabled: bool,
) {
    let grid = egui::Stroke::new(1.0, BORDER.gamma_multiply(0.55));
    let plot_painter = ui.painter().with_clip_rect(plot_viewport);
    let axis_painter = ui.painter().with_clip_rect(axis_viewport);
    let tick_divisions = y_tick_divisions(plot.height());
    for index in 0..=tick_divisions {
        let fraction = index as f32 / tick_divisions as f32;
        let y = plot.bottom() - plot.height() * fraction;
        if grid_enabled {
            plot_painter.line_segment(
                [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
                grid,
            );
        }
        let value = y_range.0 + (y_range.1 - y_range.0) * fraction as f64;
        axis_painter.text(
            egui::pos2(y_axis.left() + 6.0, y),
            Align2::LEFT_CENTER,
            format!("{value:.1}"),
            mono_font(10.0, 400),
            TEXT_MUTED,
        );
    }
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
        let layout = compute_lanes((0.0, 10.0, 400.0, 160.0), &visible, LaneMode::Split, 0.0);

        assert_eq!(layout.lanes.len(), 2);
        assert_eq!(layout.max_scroll, 0.0);
        assert_eq!(layout.lanes[0].h, 77.0);
        assert_eq!(layout.lanes[1].y, layout.lanes[0].y + 77.0 + LANE_GAP);
    }

    #[test]
    fn x_mapping_covers_plot_edges() {
        assert_eq!(map_x(10.0, (10.0, 20.0), 50.0, 500.0), 50.0);
        assert_eq!(map_x(20.0, (10.0, 20.0), 50.0, 500.0), 550.0);
    }

    #[test]
    fn y_mapping_inverts_lower_and_upper_values() {
        assert_eq!(map_y(-5.0, (-5.0, 5.0), 300.0, 200.0), 300.0);
        assert_eq!(map_y(5.0, (-5.0, 5.0), 300.0, 200.0), 100.0);
    }

    #[test]
    fn short_lanes_use_fewer_y_ticks() {
        assert_eq!(y_tick_divisions(MIN_LANE_HEIGHT), 2);
        assert_eq!(y_tick_divisions(72.0), 4);
    }
}
