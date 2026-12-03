pub mod layout;
pub mod renderer;
pub mod scene;

use canscope_app_core::{AppState, ChartViewState, Command, PanelId, TimeFormat, format_time};
use egui::{Align2, Color32, Pos2, Rect, Sense, Ui};

use crate::chart::renderer::{ChartRenderer, LodInstance};
use crate::data::client::ChartDataClient;
use crate::theme::{BG_PRIMARY, BORDER, TEXT_PRIMARY, TEXT_SECONDARY};
use wgpu::TextureFormat;

pub fn render(
    ui: &mut Ui,
    rect: Rect,
    state: &mut AppState,
    client: &mut ChartDataClient,
    latest: f64,
    target_format: TextureFormat,
) {
    let Some(panel_id) = state
        .panels
        .iter()
        .find(|panel| panel.kind == canscope_app_core::PanelKind::Chart)
        .map(|panel| panel.id)
    else {
        client.release_pin();
        ui.advance_cursor_after_rect(rect);
        return;
    };

    let toolbar_height = 32.0;
    let toolbar_rect = Rect::from_min_size(rect.min, egui::vec2(rect.width(), toolbar_height));
    render_toolbar(ui, toolbar_rect, state, panel_id, latest);

    let plot_height = (rect.height() - toolbar_height - 24.0).max(80.0);
    let plot_rect = Rect::from_min_size(
        rect.min + egui::vec2(48.0, toolbar_height),
        egui::vec2((rect.width() - 56.0).max(1.0), plot_height),
    );
    let y_axis_rect = Rect::from_min_max(
        egui::pos2(rect.left(), plot_rect.top()),
        egui::pos2(plot_rect.left(), plot_rect.bottom()),
    );
    let plot_response = ui.interact(
        plot_rect,
        ui.scope_id().with(("chart-plot", panel_id.0)),
        Sense::click_and_drag(),
    );
    let y_axis_response = ui.interact(
        y_axis_rect,
        ui.scope_id().with(("chart-y-axis", panel_id.0)),
        Sense::drag(),
    );

    let Some((view, visible, signals)) = chart_snapshot(state) else {
        client.release_pin();
        ui.advance_cursor_after_rect(rect);
        return;
    };
    client.sync_pause_pin(&view, &visible, latest);
    let mut scene = match client.update(
        &view,
        (plot_rect.width(), plot_rect.height()),
        &visible,
        latest,
    ) {
        Ok(scene) => scene,
        Err(error) => {
            tracing::error!(?error, "failed to query chart data");
            paint_query_error(ui, rect, plot_rect);
            return;
        }
    };

    let mapping_revision = view.revision;
    handle_view_input(ViewInputContext {
        ui,
        state,
        panel_id,
        latest,
        plot: plot_rect,
        plot_response: &plot_response,
        y_axis_response: &y_axis_response,
        scene: &scene,
        y_key: visible.first(),
    });

    if let Some((updated_view, updated_visible, _)) = chart_snapshot(state) {
        client.sync_pause_pin(&updated_view, &updated_visible, latest);
        if updated_view.revision != mapping_revision {
            match client.update(
                &updated_view,
                (plot_rect.width(), plot_rect.height()),
                &updated_visible,
                latest,
            ) {
                Ok(updated_scene) => scene = updated_scene,
                Err(error) => {
                    tracing::error!(?error, "failed to update chart view");
                    paint_query_error(ui, rect, plot_rect);
                    return;
                }
            }
        }
    }

    update_cursor(
        state,
        client,
        panel_id,
        plot_rect,
        &plot_response,
        scene.x_range,
        visible.first(),
    );
    let view = state
        .chart
        .as_ref()
        .map(|chart| chart.view.clone())
        .unwrap_or_default();

    ui.painter().rect_filled(plot_rect, 2.0, BG_PRIMARY);
    ui.painter().rect_stroke(
        plot_rect,
        2.0,
        egui::Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    layout::draw_grid(
        ui,
        plot_rect,
        scene.x_range,
        scene.y_range,
        view.time_format,
    );
    let plot_painter = ui.painter().with_clip_rect(plot_rect);

    let mut lod_instances = Vec::new();
    for series in &scene.series {
        let bucket_count = series.lod.len().max(1) as f32;
        let half_width_ndc =
            (scene.plot_size.0 / bucket_count).min(1.0) / scene.plot_size.0.max(1.0);
        for lod in &series.lod {
            let x_fraction = ((lod.x_ms - scene.x_range.0)
                / (scene.x_range.1 - scene.x_range.0).max(f64::EPSILON))
            .clamp(0.0, 1.0);
            let y_min_fraction = ((lod.min - scene.y_range.0)
                / (scene.y_range.1 - scene.y_range.0).max(f64::EPSILON))
            .clamp(0.0, 1.0);
            let y_max_fraction = ((lod.max - scene.y_range.0)
                / (scene.y_range.1 - scene.y_range.0).max(f64::EPSILON))
            .clamp(0.0, 1.0);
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
                    layout::map_x(*x_ms, scene.x_range, plot_rect.left(), plot_rect.width()),
                    layout::map_y(
                        *value,
                        scene.y_range,
                        plot_rect.bottom(),
                        plot_rect.height(),
                    ),
                );
                if let Some(previous) = previous {
                    plot_painter.line_segment(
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
        plot_painter.text(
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

    paint_cursor(ui, state, client, &signals, plot_rect, &scene);
    ui.advance_cursor_after_rect(rect);
}

fn chart_snapshot(
    state: &AppState,
) -> Option<(
    ChartViewState,
    Vec<canscope_chartdata::SeriesKey>,
    Vec<canscope_app_core::ChartSignalRef>,
)> {
    state.chart.as_ref().map(|chart| {
        (
            chart.view.clone(),
            chart.visible.iter().cloned().collect(),
            chart.signals.clone(),
        )
    })
}

fn render_toolbar(ui: &mut Ui, rect: Rect, state: &mut AppState, panel_id: PanelId, latest: f64) {
    ui.painter().rect_filled(rect, 4.0, BG_PRIMARY);
    ui.painter().text(
        rect.left_center() + egui::vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        "合成曲线",
        egui::FontId::proportional(13.0),
        TEXT_PRIMARY,
    );

    let view = state
        .chart
        .as_ref()
        .map(|chart| chart.view.clone())
        .unwrap_or_default();
    let button_y = rect.top() + 4.0;
    let pause_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 104.0, button_y),
        egui::vec2(54.0, 24.0),
    );
    if ui
        .put(
            pause_rect,
            egui::Button::new(if view.paused { "继续" } else { "暂停" }),
        )
        .clicked()
    {
        state.apply(Command::TogglePause {
            panel: panel_id,
            latest_secs: latest,
        });
    }

    let follow_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 164.0, button_y),
        egui::vec2(54.0, 24.0),
    );
    if ui.put(follow_rect, egui::Button::new("跟随")).clicked() {
        state.apply(Command::SetFollowLatest {
            panel: panel_id,
            span_secs: 60.0,
        });
    }

    let format_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 224.0, button_y),
        egui::vec2(76.0, 24.0),
    );
    if ui
        .put(
            format_rect,
            egui::Button::new(time_format_label(view.time_format)),
        )
        .clicked()
    {
        state.apply(Command::SetTimeFormat {
            panel: panel_id,
            format: next_time_format(view.time_format),
        });
    }
}

fn time_format_label(format: TimeFormat) -> &'static str {
    match format {
        TimeFormat::RelativeSecs => "秒",
        TimeFormat::RelativeMmSs => "mm:ss",
        TimeFormat::Clock => "时钟",
    }
}

fn next_time_format(format: TimeFormat) -> TimeFormat {
    match format {
        TimeFormat::RelativeSecs => TimeFormat::RelativeMmSs,
        TimeFormat::RelativeMmSs => TimeFormat::Clock,
        TimeFormat::Clock => TimeFormat::RelativeSecs,
    }
}

struct ViewInputContext<'a> {
    ui: &'a Ui,
    state: &'a mut AppState,
    panel_id: PanelId,
    latest: f64,
    plot: Rect,
    plot_response: &'a egui::Response,
    y_axis_response: &'a egui::Response,
    scene: &'a crate::chart::scene::ChartScene,
    y_key: Option<&'a canscope_chartdata::SeriesKey>,
}

fn handle_view_input(context: ViewInputContext<'_>) {
    let ViewInputContext {
        ui,
        state,
        panel_id,
        latest,
        plot,
        plot_response,
        y_axis_response,
        scene,
        y_key,
    } = context;
    if plot_response.double_clicked() {
        state.apply(Command::SetFollowLatest {
            panel: panel_id,
            span_secs: 60.0,
        });
        state.apply(Command::ClearYOverride {
            panel: panel_id,
            key: None,
        });
        return;
    }

    let (scroll_delta, zoom_delta) =
        ui.input(|input| (input.smooth_scroll_delta(), input.zoom_delta()));
    if plot_response.hovered() {
        if scroll_delta.y != 0.0 {
            if let Some(pointer) = plot_response.hover_pos() {
                let range_secs = (scene.x_range.0 / 1000.0, scene.x_range.1 / 1000.0);
                let anchor_secs = range_secs.0
                    + (pointer.x - plot.left()) as f64 / plot.width() as f64
                        * (range_secs.1 - range_secs.0);
                state.apply(Command::ZoomX {
                    panel: panel_id,
                    anchor_secs,
                    factor: f64::from((-scroll_delta.y * 0.0015).exp()),
                    latest_secs: latest,
                });
            }
        } else if (zoom_delta - 1.0).abs() > 0.001 {
            if let Some(pointer) = plot_response.hover_pos() {
                let range_secs = (scene.x_range.0 / 1000.0, scene.x_range.1 / 1000.0);
                let anchor_secs = range_secs.0
                    + (pointer.x - plot.left()) as f64 / plot.width() as f64
                        * (range_secs.1 - range_secs.0);
                state.apply(Command::ZoomX {
                    panel: panel_id,
                    anchor_secs,
                    factor: f64::from(1.0 / zoom_delta),
                    latest_secs: latest,
                });
            }
        }
    }
    if plot_response.dragged_by(egui::PointerButton::Primary) {
        state.apply(Command::PanX {
            panel: panel_id,
            delta_frac: f64::from(-plot_response.drag_delta().x / plot.width()),
            latest_secs: latest,
        });
    }

    let Some(key) = y_key else {
        return;
    };
    if y_axis_response.hovered() && scroll_delta.y != 0.0 {
        if let Some(pointer) = y_axis_response.hover_pos() {
            let anchor_frac = (plot.bottom() - pointer.y) as f64 / plot.height() as f64;
            state.apply(Command::ZoomY {
                panel: panel_id,
                key: key.clone(),
                base_range: scene.y_range,
                anchor_frac,
                factor: f64::from((-scroll_delta.y * 0.0015).exp()),
            });
        }
    }
    if y_axis_response.dragged_by(egui::PointerButton::Primary) {
        state.apply(Command::PanY {
            panel: panel_id,
            key: key.clone(),
            base_range: scene.y_range,
            delta_frac: f64::from(-y_axis_response.drag_delta().y / plot.height()),
        });
    }
}

fn update_cursor(
    state: &mut AppState,
    client: &ChartDataClient,
    panel_id: PanelId,
    plot: Rect,
    response: &egui::Response,
    x_range_ms: (f64, f64),
    snap_key: Option<&canscope_chartdata::SeriesKey>,
) {
    let time = if response.hovered() {
        response.hover_pos().map(|pointer| {
            let range_secs = (x_range_ms.0 / 1000.0, x_range_ms.1 / 1000.0);
            let fraction = ((pointer.x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64;
            let time = range_secs.0 + (range_secs.1 - range_secs.0) * fraction;
            snap_key
                .and_then(|key| client.read_at(key, time).map(|sample| sample.timestamp))
                .unwrap_or(time)
        })
    } else {
        None
    };

    let current = state.chart.as_ref().and_then(|chart| chart.view.cursor);
    if current != time {
        state.apply(Command::SetCursor {
            panel: panel_id,
            time,
        });
    }
}

fn paint_cursor(
    ui: &Ui,
    state: &AppState,
    client: &ChartDataClient,
    signals: &[canscope_app_core::ChartSignalRef],
    plot: Rect,
    scene: &crate::chart::scene::ChartScene,
) {
    let Some(view) = state.chart.as_ref().map(|chart| &chart.view) else {
        return;
    };
    let Some(time) = view.cursor else {
        return;
    };
    let painter = ui.painter().with_clip_rect(plot);
    let x = layout::map_x(time * 1000.0, scene.x_range, plot.left(), plot.width());
    painter.line_segment(
        [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
        egui::Stroke::new(1.0, TEXT_PRIMARY),
    );

    let mut lines = vec![format_time(time, view.time_format, None)];
    let mut rendered = 0usize;
    for signal in signals
        .iter()
        .filter(|signal| {
            state
                .chart
                .as_ref()
                .is_some_and(|chart| chart.visible.contains(&signal.key))
        })
        .take(7)
    {
        let value = client
            .read_at(&signal.key, time)
            .map(|sample| format!("{:.3} {}", sample.value, signal.unit))
            .unwrap_or_else(|| "—".to_string());
        lines.push(format!("{}: {value}", signal.name));
        rendered += 1;
    }
    let hidden_count = signals
        .iter()
        .filter(|signal| {
            state
                .chart
                .as_ref()
                .is_some_and(|chart| chart.visible.contains(&signal.key))
        })
        .count()
        .saturating_sub(rendered);
    if hidden_count > 0 {
        lines.push(format!("… 另有 {hidden_count} 个信号"));
    }

    let text = lines.join("\n");
    let text_height = lines.len() as f32 * 16.0;
    let background = Rect::from_min_size(
        plot.left_top() + egui::vec2(8.0, 8.0),
        egui::vec2((plot.width() - 16.0).clamp(0.0, 210.0), text_height + 8.0),
    );
    painter.rect_filled(background, 3.0, Color32::from_black_alpha(190));
    painter.text(
        background.left_top() + egui::vec2(5.0, 4.0),
        Align2::LEFT_TOP,
        text,
        egui::FontId::monospace(10.0),
        TEXT_SECONDARY,
    );
}

fn paint_query_error(ui: &mut Ui, rect: Rect, plot_rect: Rect) {
    ui.painter().text(
        plot_rect.center(),
        Align2::CENTER_CENTER,
        "图表数据查询失败",
        egui::FontId::proportional(14.0),
        TEXT_PRIMARY,
    );
    ui.advance_cursor_after_rect(rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::{PanelKind, XView};
    use canscope_chartdata::{ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta};
    use egui_kittest::{Harness, kittest::Queryable};
    use parking_lot::RwLock;
    use std::sync::Arc;

    fn chart_state() -> (AppState, PanelId) {
        let mut state = AppState::default();
        let event = state.apply(Command::OpenPanel(PanelKind::Chart));
        let panel_id = match event {
            canscope_app_core::Event::PanelOpened(panel_id) => panel_id,
            other => panic!("unexpected event: {other:?}"),
        };
        (state, panel_id)
    }

    fn input_scene() -> crate::chart::scene::ChartScene {
        crate::chart::scene::ChartScene {
            x_range: (60_000.0, 120_000.0),
            y_range: (0.0, 10.0),
            auto_y_range: (0.0, 10.0),
            plot_size: (200.0, 100.0),
            series: Vec::new(),
            signals: Vec::new(),
            revision: 1,
            layout_revision: 0,
        }
    }

    fn show_view_input(
        ui: &Ui,
        state: &mut AppState,
        panel_id: PanelId,
        y_key: Option<&SeriesKey>,
    ) {
        let plot = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
        let y_axis = Rect::from_min_size(Pos2::new(200.0, 0.0), egui::vec2(48.0, 100.0));
        let plot_response = ui.interact(
            plot,
            ui.scope_id().with("test-plot"),
            Sense::click_and_drag(),
        );
        let y_response = ui.interact(y_axis, ui.scope_id().with("test-y-axis"), Sense::drag());
        handle_view_input(ViewInputContext {
            ui,
            state,
            panel_id,
            latest: 120.0,
            plot,
            plot_response: &plot_response,
            y_axis_response: &y_response,
            scene: &input_scene(),
            y_key,
        });
    }

    fn show_cursor_input(
        ui: &Ui,
        state: &mut AppState,
        client: &ChartDataClient,
        panel_id: PanelId,
        snap_key: Option<&SeriesKey>,
    ) {
        let plot = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
        let response = ui.interact(
            plot,
            ui.scope_id().with("test-cursor-plot"),
            Sense::click_and_drag(),
        );
        update_cursor(
            state,
            client,
            panel_id,
            plot,
            &response,
            (60_000.0, 120_000.0),
            snap_key,
        );
    }

    fn chart_client_with_sample() -> (ChartDataClient, SeriesKey) {
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            1024 * 1024,
        ))));
        let key = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "test".into(),
        };
        store
            .write()
            .register(
                key.clone(),
                SeriesMeta {
                    unit: "V".into(),
                    physical_min: None,
                    physical_max: None,
                    precision: Precision::F32,
                },
            )
            .unwrap();
        store
            .write()
            .append_batch(&[(key.clone(), vec![(91.0, 2.0f32)])])
            .unwrap();
        (ChartDataClient::new(store, Vec::new(), None), key)
    }

    #[test]
    fn plot_wheel_zoom_uses_pointer_anchor_and_leaves_follow_mode() {
        let (mut state, panel_id) = chart_state();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_view_input(ui, &mut state, panel_id, None));

        harness.hover_at(Pos2::new(100.0, 50.0));
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        let view = &state.chart.as_ref().unwrap().view;
        assert!(matches!(view.x, XView::Manual { .. }));
        assert!(view.x_range(120.0).1 - view.x_range(120.0).0 < 60.0);
    }

    #[test]
    fn plot_drag_pans_the_manual_range() {
        let (mut state, panel_id) = chart_state();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_view_input(ui, &mut state, panel_id, None));
        let start = Pos2::new(100.0, 50.0);
        let end = Pos2::new(80.0, 50.0);

        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();
        drop(harness);

        let view = &state.chart.as_ref().unwrap().view;
        assert!(matches!(view.x, XView::Manual { .. }));
        assert!(view.x_range(120.0).0 > 60.0);
    }

    #[test]
    fn y_axis_wheel_zoom_creates_an_override() {
        let (mut state, panel_id) = chart_state();
        let key = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "test".into(),
        };
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_view_input(ui, &mut state, panel_id, Some(&key)));

        harness.hover_at(Pos2::new(220.0, 50.0));
        harness.run();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        let range = state
            .chart
            .as_ref()
            .unwrap()
            .view
            .y
            .0
            .get(&key)
            .copied()
            .unwrap();
        assert!(range.1 - range.0 < 10.0);
    }

    #[test]
    fn y_axis_drag_moves_the_override_with_pointer_direction() {
        let (mut state, panel_id) = chart_state();
        let key = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "test".into(),
        };
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_view_input(ui, &mut state, panel_id, Some(&key)));
        let start = Pos2::new(220.0, 50.0);
        let end = Pos2::new(220.0, 70.0);

        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();
        drop(harness);

        let range = state
            .chart
            .as_ref()
            .unwrap()
            .view
            .y
            .0
            .get(&key)
            .copied()
            .unwrap();
        assert!(range.0 > 0.0 && range.1 > 10.0);
    }

    #[test]
    fn cursor_hover_snaps_to_nearest_sample_time() {
        let (mut state, panel_id) = chart_state();
        let (client, key) = chart_client_with_sample();
        state.chart.as_mut().unwrap().visible.insert(key.clone());
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_cursor_input(ui, &mut state, &client, panel_id, Some(&key)));

        harness.hover_at(Pos2::new(100.0, 50.0));
        harness.run();
        drop(harness);

        assert_eq!(state.chart.as_ref().unwrap().view.cursor, Some(91.0));
    }

    #[test]
    fn cursor_hover_keeps_time_without_visible_signal() {
        let (mut state, panel_id) = chart_state();
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_cursor_input(ui, &mut state, &client, panel_id, None));

        harness.hover_at(Pos2::new(100.0, 50.0));
        harness.run();
        drop(harness);

        assert_eq!(state.chart.as_ref().unwrap().view.cursor, Some(90.0));
    }

    #[test]
    fn pause_button_updates_view_state() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 32.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| render_toolbar(ui, rect, &mut state, panel_id, 120.0));

        harness.get_by_label("暂停").click();
        harness.run();
        drop(harness);

        assert!(state.chart.as_ref().unwrap().view.paused);
    }

    #[test]
    fn follow_button_clears_pause_and_resets_range() {
        let (mut state, panel_id) = chart_state();
        state.chart.as_mut().unwrap().view.paused = true;
        state.chart.as_mut().unwrap().view.x = XView::Manual { lo: 30.0, hi: 60.0 };
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 32.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| render_toolbar(ui, rect, &mut state, panel_id, 120.0));

        harness.get_by_label("跟随").click();
        harness.run();
        drop(harness);

        assert!(!state.chart.as_ref().unwrap().view.paused);
        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::FollowLatest {
                span_secs: 60.0,
                padding_secs: 0.0,
            }
        );
    }

    #[test]
    fn time_format_button_cycles_view_format() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 32.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| render_toolbar(ui, rect, &mut state, panel_id, 120.0));

        harness.get_by_label("秒").click();
        harness.run();
        drop(harness);

        assert_eq!(
            state.chart.as_ref().unwrap().view.time_format,
            TimeFormat::RelativeMmSs
        );
    }
}
