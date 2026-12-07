use egui::{CornerRadius, Rect, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;

use canscope_app_core::{Event, PlaylistEntrySnapshot, TimeFormat, format_chart_time};

use crate::data::client::ChartDataClient;
use crate::ui::components;

pub fn render(
    root: &mut Ui,
    latest: f64,
    time_format: TimeFormat,
    client: &ChartDataClient,
    playlist: &[PlaylistEntrySnapshot],
) -> Vec<Event> {
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    let info = client.session_info();
    egui::Panel::bottom("statusbar")
        .exact_size(24.0)
        .show(root, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, palette.bg_secondary);
            ui.horizontal(|ui| {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(3), palette.bg_tertiary);
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        rect.expand(1.0),
                        CornerRadius::same(3),
                        Stroke::new(2.0, palette.focus_ring),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.put(
                    Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                    components::icon_with_color(Lucide::Settings, 14.0, palette.text_secondary),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "打开设置")
                });
                if response.on_hover_text("设置").clicked() {
                    events.push(Event::SettingsRequested);
                }
                ui.separator();
                ui.colored_label(palette.success, "准备就绪");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "缓存 {} KB",
                        (info.raw_bytes + info.lod_bytes) / 1024
                    ));
                    ui.separator();
                    ui.label(format!("数据点 {}", info.total_samples));
                    ui.separator();
                    ui.label(format_chart_time(latest, time_format, playlist));
                });
            });
        });
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::sync::Arc;

    #[test]
    fn settings_button_requests_settings() {
        let session = crate::data::session_runtime::SessionRuntime::default();
        let client = ChartDataClient::new(Arc::clone(&session.store), Vec::new(), None);
        let events = std::cell::RefCell::new(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            events
                .borrow_mut()
                .extend(render(ui, 0.0, TimeFormat::default(), &client, &[]));
        });

        harness.get_by_label("打开设置").click();
        harness.run();

        assert!(events.borrow().contains(&Event::SettingsRequested));
    }
}
