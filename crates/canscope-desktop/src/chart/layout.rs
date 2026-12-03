use canscope_app_core::{TimeFormat, format_axis_tick};
use egui::{Align2, Rect, Ui};

use crate::theme::{BORDER, TEXT_MUTED};

pub fn map_x(value: f64, range: (f64, f64), left: f32, width: f32) -> f32 {
    let span = (range.1 - range.0).max(f64::EPSILON);
    left + ((value - range.0) / span * width as f64) as f32
}

pub fn map_y(value: f64, range: (f64, f64), bottom: f32, height: f32) -> f32 {
    let span = (range.1 - range.0).max(f64::EPSILON);
    bottom - ((value - range.0) / span * height as f64) as f32
}

pub fn draw_grid(
    ui: &Ui,
    plot: Rect,
    x_range: (f64, f64),
    y_range: (f64, f64),
    time_format: TimeFormat,
) {
    let grid = egui::Stroke::new(1.0, BORDER.gamma_multiply(0.55));
    for index in 0..=5 {
        let fraction = index as f32 / 5.0;
        let x = plot.left() + plot.width() * fraction;
        ui.painter().line_segment(
            [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            grid,
        );
        let seconds = x_range.0 + (x_range.1 - x_range.0) * fraction as f64;
        ui.painter().text(
            egui::pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            format_axis_tick(seconds / 1000.0, time_format, None),
            egui::FontId::monospace(10.0),
            TEXT_MUTED,
        );
    }
    for index in 0..=4 {
        let fraction = index as f32 / 4.0;
        let y = plot.bottom() - plot.height() * fraction;
        ui.painter().line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            grid,
        );
        let value = y_range.0 + (y_range.1 - y_range.0) * fraction as f64;
        ui.painter().text(
            egui::pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{value:.1}"),
            egui::FontId::monospace(10.0),
            TEXT_MUTED,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
