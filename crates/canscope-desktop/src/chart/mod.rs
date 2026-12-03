pub mod layout;
pub mod renderer;
pub mod scene;

use canscope_app_core::AppState;
use egui::{Align2, Color32, Rect, Sense, Ui};

use crate::chart::renderer::{ChartRenderer, LodInstance};
use crate::data::client::ChartDataClient;
use crate::theme::{BG_PRIMARY, BORDER, TEXT_PRIMARY};
use wgpu::TextureFormat;

pub fn render(
    ui: &mut Ui,
    rect: Rect,
    state: &AppState,
    client: &mut ChartDataClient,
    latest: f64,
    target_format: TextureFormat,
) {
    let toolbar_height = 32.0;
    let toolbar_rect = Rect::from_min_size(rect.min, egui::vec2(rect.width(), toolbar_height));
    ui.painter().rect_filled(toolbar_rect, 4.0, BG_PRIMARY);
    ui.painter().text(
        toolbar_rect.left_center() + egui::vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        "合成曲线",
        egui::FontId::proportional(13.0),
        TEXT_PRIMARY,
    );

    let plot_height = (rect.height() - toolbar_height - 24.0).max(80.0);
    let plot_rect = Rect::from_min_size(
        rect.min + egui::vec2(48.0, toolbar_height),
        egui::vec2((rect.width() - 56.0).max(1.0), plot_height),
    );

    let visible = state
        .chart
        .as_ref()
        .map(|chart| chart.visible.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let scene = match client.update((plot_rect.width(), plot_rect.height()), &visible, latest) {
        Ok(scene) => scene,
        Err(error) => {
            tracing::error!(?error, "failed to query chart data");
            ui.painter().text(
                plot_rect.center(),
                Align2::CENTER_CENTER,
                "图表数据查询失败",
                egui::FontId::proportional(14.0),
                TEXT_PRIMARY,
            );
            let _ = ui.allocate_rect(rect, Sense::hover());
            return;
        }
    };
    let x_range = scene.x_range;
    let y_range = scene.y_range;

    ui.painter().rect_filled(plot_rect, 2.0, BG_PRIMARY);
    ui.painter().rect_stroke(
        plot_rect,
        2.0,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );

    layout::draw_grid(ui, plot_rect, x_range, y_range);

    let mut lod_instances = Vec::new();
    for series in &scene.series {
        let bucket_count = series.lod.len().max(1) as f32;
        let half_width_ndc =
            (scene.plot_size.0 / bucket_count).min(1.0) / scene.plot_size.0.max(1.0);
        for lod in &series.lod {
            let x_fraction = ((lod.x_ms - x_range.0) / (x_range.1 - x_range.0).max(f64::EPSILON))
                .clamp(0.0, 1.0);
            let y_min_fraction =
                ((lod.min - y_range.0) / (y_range.1 - y_range.0).max(f64::EPSILON)).clamp(0.0, 1.0);
            let y_max_fraction =
                ((lod.max - y_range.0) / (y_range.1 - y_range.0).max(f64::EPSILON)).clamp(0.0, 1.0);
            lod_instances.push(LodInstance {
                x_ndc: x_fraction as f32 * 2.0 - 1.0,
                y_min_ndc: y_min_fraction as f32 * 2.0 - 1.0,
                y_max_ndc: y_max_fraction as f32 * 2.0 - 1.0,
                half_width_ndc,
                r: series.color[0] as f32 / 255.0,
                g: series.color[1] as f32 / 255.0,
                b: series.color[2] as f32 / 255.0,
                a: series.color[3] as f32 / 255.0,
            });
        }
        for raw in &series.raw {
            let mut previous: Option<egui::Pos2> = None;
            for (x_ms, value) in raw {
                let point = egui::pos2(
                    layout::map_x(*x_ms, x_range, plot_rect.left(), plot_rect.width()),
                    layout::map_y(*value, y_range, plot_rect.bottom(), plot_rect.height()),
                );
                if let Some(previous) = previous {
                    ui.painter().line_segment(
                        [previous, point],
                        egui::Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(
                                series.color[0],
                                series.color[1],
                                series.color[2],
                                series.color[3],
                            ),
                        ),
                    );
                }
                previous = Some(point);
            }
        }
    }

    if !lod_instances.is_empty() {
        let callback = egui_wgpu::Callback::new_paint_callback(
            plot_rect,
            ChartRenderer::new(
                lod_instances,
                scene.revision,
                scene.layout_revision,
                target_format,
                client.bench_metrics(),
            ),
        );
        ui.painter().add(egui::Shape::Callback(callback));
    }

    let legend_x = plot_rect.right() - 150.0;
    for (index, signal) in scene.signals.iter().enumerate() {
        let y = plot_rect.top() + 10.0 + index as f32 * 18.0;
        ui.painter().text(
            egui::pos2(legend_x, y),
            Align2::LEFT_TOP,
            &signal.name,
            egui::FontId::proportional(11.0),
            Color32::from_rgba_unmultiplied(
                signal.color[0],
                signal.color[1],
                signal.color[2],
                signal.color[3],
            ),
        );
    }

    let _ = ui.allocate_rect(rect, Sense::hover());
}
