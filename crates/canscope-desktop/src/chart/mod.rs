pub mod layout;
pub mod renderer;
pub mod scene;

use canscope_app_core::{
    AppState, ChartViewState, Command, Event, LaneMode, PanelId, PlaylistEntrySnapshot, TimeFormat,
    format_chart_time,
};
use egui::{Align2, Id, Pos2, Rect, Sense, Ui};
use egui_lucide::Lucide;

use crate::chart::renderer::{ChartRenderer, LodInstance};
use crate::chart::scene::ChartScene;
use crate::data::client::ChartDataClient;
use crate::theme::{mono_font, sans_font, signal_color};
use crate::ui::components;
use crate::ui::sidebar::SidebarState;
use canscope_chartdata::SeriesKey;
use wgpu::TextureFormat;

const LANE_SCROLLBAR_WIDTH: f32 = 8.0;
const LANE_SCROLLBAR_GAP: f32 = 4.0;
const LANE_SCROLLBAR_GUTTER: f32 = LANE_SCROLLBAR_WIDTH + LANE_SCROLLBAR_GAP;
const LANE_TITLE_WIDTH: f32 = 16.0;
const Y_AXIS_TICK_LABEL_INSET: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum XMeasurementMode {
    Time,
    DeltaTime,
    #[default]
    Off,
}

fn x_measurement_mode_id(panel_id: PanelId) -> Id {
    Id::unique(("chart-x-measurement-mode", panel_id.0))
}

fn x_measurement_mode(ctx: &egui::Context, panel_id: PanelId) -> XMeasurementMode {
    ctx.data(|data| data.get_temp(x_measurement_mode_id(panel_id)))
        .unwrap_or_default()
}

pub(crate) fn render_plot(
    ui: &mut Ui,
    rect: Rect,
    state: &mut AppState,
    client: &mut ChartDataClient,
    latest: f64,
    target_format: TextureFormat,
    panel_id: PanelId,
    playlist: &[PlaylistEntrySnapshot],
) {
    let palette = crate::theme::palette(ui.ctx());
    let x_axis_height = 22.0;
    let area = (
        rect.left(),
        rect.top(),
        rect.width(),
        (rect.height() - x_axis_height).max(1.0),
    );

    let Some((view, visible, signals)) = chart_snapshot(state) else {
        client.release_pin();
        ui.advance_cursor_after_rect(rect);
        return;
    };
    let measurement_mode = x_measurement_mode(ui.ctx(), panel_id);

    let ordered_visible = match view.lanes {
        LaneMode::Overlay => ordered_visible(&visible, view.primary_signal.as_ref()),
        LaneMode::Split => visible.clone(),
    };
    let scroll_id = lane_scroll_id(ui, panel_id);
    let saved_scroll = ui
        .ctx()
        .data(|data| data.get_temp::<f32>(scroll_id))
        .unwrap_or_default();
    let layout_area = chart_area_for_lane_mode(area, view.lanes);
    let mut lane_layout = layout::compute_lanes_with_axis_width(
        layout_area,
        &ordered_visible,
        view.lanes,
        saved_scroll,
        view.y_axis_viewport_width,
    );
    let (scroll_offset, lane_scrollbar) = handle_lane_scrollbar(ui, panel_id, &lane_layout);
    if scroll_offset != lane_layout.scroll_offset {
        lane_layout = layout::compute_lanes_with_axis_width(
            layout_area,
            &ordered_visible,
            view.lanes,
            scroll_offset,
            view.y_axis_viewport_width,
        );
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(scroll_id, lane_layout.scroll_offset));
    let plot_rect = rect_from_geometry(lane_layout.plot);
    let plot_response = ui.interact(
        plot_rect,
        ui.scope_id().with(("chart-plot", panel_id.0)),
        Sense::click_and_drag(),
    );
    let x_axis_rect = Rect::from_min_size(
        plot_rect.left_bottom(),
        egui::vec2(
            plot_rect.width(),
            (rect.bottom() - plot_rect.bottom()).max(0.0),
        ),
    );
    let x_axis_response = ui.interact(
        x_axis_rect,
        ui.scope_id().with(("chart-x-axis", panel_id.0)),
        Sense::click_and_drag(),
    );
    let x_axis_cursor = if x_axis_response.dragged_by(egui::PointerButton::Primary) {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::Grab
    };
    let x_axis_response = x_axis_response.on_hover_cursor(x_axis_cursor);

    let mut query_keys = match view.lanes {
        LaneMode::Overlay => visible.clone(),
        LaneMode::Split => lane_layout
            .lanes
            .iter()
            .map(|lane| lane.key.clone())
            .collect(),
    };
    query_keys.sort();

    client.sync_pause_pin(&view, &visible, latest);
    let mut scene = match client.update(
        &view,
        (plot_rect.width(), plot_rect.height()),
        &query_keys,
        latest,
        &lane_layout,
    ) {
        Ok(scene) => scene,
        Err(error) => {
            tracing::error!(?error, "failed to query chart data");
            paint_query_error(ui, rect, plot_rect);
            paint_lane_scrollbar(ui, lane_scrollbar);
            return;
        }
    };

    let y_axes = create_y_axis_interactions(ui, panel_id, &lane_layout, &scene);
    let snap_key = chart_snap_key(
        view.snap_to_samples,
        &plot_response,
        view.lanes,
        &lane_layout,
        &scene,
    );
    let measurement_dragging = handle_measurement_input(MeasurementInputContext {
        ui,
        state,
        client,
        panel_id,
        mode: measurement_mode,
        plot: plot_rect,
        response: &plot_response,
        x_range_ms: scene.x_range,
        snap_key: snap_key.as_ref(),
    });
    handle_view_input(ViewInputContext {
        ui,
        state,
        panel_id,
        latest,
        plot: plot_rect,
        plot_response: &plot_response,
        x_axis_response: &x_axis_response,
        y_axes: &y_axes,
        scene: &scene,
        measurement_dragging,
    });

    if let Some((updated_view, updated_visible, _)) = chart_snapshot(state) {
        client.sync_pause_pin(&updated_view, &updated_visible, latest);
        if updated_view.revision != view.revision {
            match client.update(
                &updated_view,
                (plot_rect.width(), plot_rect.height()),
                &query_keys,
                latest,
                &lane_layout,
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
        snap_key.as_ref(),
        measurement_mode,
    );
    let view = state
        .chart
        .as_ref()
        .map(|chart| chart.view.clone())
        .unwrap_or_default();

    ui.painter().rect_filled(rect, 0.0, palette.bg_primary);
    ui.painter().rect_filled(plot_rect, 2.0, palette.bg_primary);
    ui.painter().rect_stroke(
        plot_rect,
        2.0,
        egui::Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
    let y_axis_rect = rect_from_geometry(lane_layout.y_axis);
    ui.painter()
        .rect_filled(y_axis_rect, 0.0, palette.bg_primary);
    ui.painter().line_segment(
        [y_axis_rect.left_top(), y_axis_rect.left_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    layout::draw_x_grid(
        ui,
        plot_rect,
        scene.x_range,
        view.time_format,
        view.grid_enabled,
        playlist,
    );
    let plot_painter = ui.painter().with_clip_rect(plot_rect);
    let y_axis_label_height = ui
        .painter()
        .layout_no_wrap("0.0".to_owned(), mono_font(10.0, 400), palette.text_muted)
        .size()
        .y;

    let mut lod_instances = Vec::new();
    for (lane_index, lane_rect) in lane_layout.lanes.iter().enumerate() {
        let Some(lane_scene) = scene_lane_for(&scene, &lane_rect.key) else {
            continue;
        };
        let lane_plot = rect_from_lane(lane_rect);
        let hide_bottom_tick_label = lane_layout.lanes.get(lane_index + 1).is_some_and(|next| {
            layout::y_axis_boundary_labels_overlap(lane_rect, next, y_axis_label_height)
        });
        let hide_top_gridline = lane_index > 0;
        let hide_bottom_gridline = lane_index + 1 < lane_layout.lanes.len();
        layout::draw_lane_grid(
            ui,
            lane_plot,
            lane_axis_rect(&lane_layout, lane_rect),
            plot_rect,
            lane_axis_viewport(&lane_layout),
            lane_scene.y_range,
            view.grid_enabled,
            hide_bottom_tick_label,
            hide_top_gridline,
            hide_bottom_gridline,
        );
        let lane_painter = plot_painter.with_clip_rect(lane_plot);
        for series in &lane_scene.series {
            let bucket_count = series.lod.len().max(1) as f32;
            let half_width_ndc =
                (scene.plot_size.0 / bucket_count).min(1.0) / scene.plot_size.0.max(1.0);
            for lod in series.lod.iter() {
                let x_fraction = ((lod.x_ms - scene.x_range.0)
                    / (scene.x_range.1 - scene.x_range.0).max(f64::EPSILON))
                .clamp(0.0, 1.0);
                let y_min_fraction = ((lod.min - series.y_range.0)
                    / (series.y_range.1 - series.y_range.0).max(f64::EPSILON))
                .clamp(0.0, 1.0);
                let y_max_fraction = ((lod.max - series.y_range.0)
                    / (series.y_range.1 - series.y_range.0).max(f64::EPSILON))
                .clamp(0.0, 1.0);
                let lane_top = (lane_rect.y - plot_rect.top()) / plot_rect.height();
                let lane_height = lane_rect.h / plot_rect.height();
                lod_instances.push(LodInstance {
                    x_ndc: x_fraction as f32 * 2.0 - 1.0,
                    y_min_ndc: lane_y_ndc(lane_top, lane_height, y_min_fraction as f32),
                    y_max_ndc: lane_y_ndc(lane_top, lane_height, y_max_fraction as f32),
                    half_width_ndc,
                    r: series.color[0] as f32 / 255.0,
                    g: series.color[1] as f32 / 255.0,
                    b: series.color[2] as f32 / 255.0,
                    a: series.color[3] as f32 / 255.0,
                });
            }
            for raw in series.raw.iter() {
                let mut previous: Option<egui::Pos2> = None;
                let marker_stride =
                    ((raw.len() as f32 / lane_plot.width().max(1.0)).ceil() as usize).max(1);
                for (index, (x_ms, value)) in raw.iter().enumerate() {
                    let point = egui::pos2(
                        layout::map_x(*x_ms, scene.x_range, plot_rect.left(), plot_rect.width()),
                        layout::map_y(
                            *value,
                            series.y_range,
                            lane_plot.bottom(),
                            lane_plot.height(),
                        ),
                    );
                    if let Some(previous) = previous {
                        lane_painter.line_segment(
                            [previous, point],
                            egui::Stroke::new(1.0, signal_color(series.color)),
                        );
                    }
                    if view.sample_markers && (index % marker_stride == 0 || index + 1 == raw.len())
                    {
                        lane_painter.circle_filled(point, 2.5, signal_color(series.color));
                    }
                    previous = Some(point);
                }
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
    layout::draw_lane_separators(ui, plot_rect, &lane_layout.lanes);

    if view.lanes == LaneMode::Overlay {
        render_signal_legend(
            ui,
            plot_rect,
            state,
            panel_id,
            &signals,
            &visible,
            view.primary_signal.as_ref(),
        );
    } else {
        render_lane_titles(
            ui,
            &lane_layout,
            state,
            panel_id,
            &signals,
            view.primary_signal.as_ref(),
        );
    }

    paint_measurements(ui, &view, plot_rect, &scene, playlist, measurement_mode);
    paint_cursor(
        ui,
        state,
        client,
        &signals,
        plot_rect,
        &scene,
        playlist,
        measurement_mode,
    );
    paint_lane_scrollbar(ui, lane_scrollbar);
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

fn menu_icon_button<R>(
    ui: &mut Ui,
    icon: Lucide,
    active: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let mut button = egui::Button::new("")
        .min_size(egui::vec2(28.0, 28.0))
        .corner_radius(egui::CornerRadius::same(4));
    if active {
        let (active_fill, _, active_stroke) = active_toolbar_button_style(palette);
        button = button.fill(active_fill).stroke(active_stroke);
    }
    let (response, menu) = egui::containers::menu::MenuButton::from_button(button).ui(ui, contents);
    let icon_color = if active {
        palette.accent
    } else {
        palette.text_secondary
    };
    let icon_rect = Rect::from_center_size(
        response.rect.left_center() + egui::vec2(8.5, 0.0),
        egui::vec2(14.0, 14.0),
    );
    ui.put(
        icon_rect,
        components::icon_with_color(icon, 14.0, icon_color)
            .image()
            .alt_text(""),
    );
    let chevron = if menu.is_some() {
        Lucide::ChevronUp
    } else {
        Lucide::ChevronDown
    };
    let chevron_rect = Rect::from_center_size(
        response.rect.right_center() - egui::vec2(7.0, 0.0),
        egui::vec2(12.0, 12.0),
    );
    ui.put(
        chevron_rect,
        components::icon(ui, chevron, 12.0).image().alt_text(""),
    );
    response
}

fn active_toolbar_button_style(
    palette: &crate::theme::Palette,
) -> (egui::Color32, egui::Color32, egui::Stroke) {
    (
        palette.bg_primary + palette.accent.linear_multiply(0.18),
        palette.bg_primary + palette.accent.linear_multiply(0.25),
        egui::Stroke::new(1.0, palette.border + palette.accent.linear_multiply(0.35)),
    )
}

fn set_active_toolbar_visuals(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let (active_fill, hovered_fill, active_stroke) = active_toolbar_button_style(palette);
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = active_fill;
    widgets.inactive.bg_stroke = active_stroke;
    widgets.hovered.bg_fill = hovered_fill;
    widgets.hovered.bg_stroke = active_stroke;
    widgets.active.bg_fill = hovered_fill;
    widgets.active.bg_stroke = active_stroke;
}

pub(crate) fn render_toolbar(
    ui: &mut Ui,
    rect: Rect,
    state: &mut AppState,
    panel_id: PanelId,
    latest: f64,
    sidebar_state: &mut SidebarState,
) -> Option<Event> {
    let palette = crate::theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
    let view = state
        .chart
        .as_ref()
        .map(|chart| chart.view.clone())
        .unwrap_or_default();
    let mut display_options = (
        view.grid_enabled,
        view.sample_markers,
        view.snap_to_samples,
        view.y_auto_fit,
        view.y_axis_viewport_width,
    );
    let mut display_options_changed = false;
    let settings_window_id = ui.scope_id().with(("chart-settings-window", panel_id.0));
    let mut settings_window = ui
        .ctx()
        .data(|data| data.get_temp::<ChartSettingsWindow>(settings_window_id))
        .unwrap_or_default();
    let signals = state
        .chart
        .as_ref()
        .map_or_else(Vec::new, |chart| chart.signals.clone());
    let selected_index = state
        .chart
        .as_ref()
        .and_then(|chart| chart.view.primary_signal.as_ref())
        .and_then(|key| signals.iter().position(|signal| &signal.key == key));
    let mut next_signals = None;
    let content_rect = rect.shrink2(egui::vec2(8.0, 4.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        egui::ScrollArea::horizontal()
            .id_salt(("chart-toolbar", panel_id.0))
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.horizontal(|ui| {
                    if components::icon_button(ui, Lucide::Plus, 14.0, "添加信号", true).clicked()
                    {
                        sidebar_state.open_add_signal_dialog();
                    }
                    if components::icon_button(
                        ui,
                        Lucide::X,
                        14.0,
                        "移除选中信号",
                        selected_index.is_some(),
                    )
                    .clicked()
                        && let Some(index) = selected_index
                    {
                        let mut reordered = signals.clone();
                        reordered.remove(index);
                        next_signals = Some(reordered);
                    }
                    if components::icon_button(
                        ui,
                        Lucide::Trash,
                        14.0,
                        "清空信号",
                        !signals.is_empty(),
                    )
                    .clicked()
                    {
                        next_signals = Some(Vec::new());
                    }
                    toolbar_separator(ui);

                    if components::icon_button(
                        ui,
                        Lucide::ChevronUp,
                        14.0,
                        "上移选中信号",
                        selected_index.is_some_and(|index| index > 0),
                    )
                    .clicked()
                        && let Some(index) = selected_index
                    {
                        let mut reordered = signals.clone();
                        reordered.swap(index, index - 1);
                        next_signals = Some(reordered);
                    }
                    if components::icon_button(
                        ui,
                        Lucide::ChevronDown,
                        14.0,
                        "下移选中信号",
                        selected_index.is_some_and(|index| index + 1 < signals.len()),
                    )
                    .clicked()
                        && let Some(index) = selected_index
                    {
                        let mut reordered = signals.clone();
                        reordered.swap(index, index + 1);
                        next_signals = Some(reordered);
                    }
                    toolbar_separator(ui);

                    let sidebar_visible = state.ui.sidebar_visible;
                    if toolbar_icon_button(
                        ui,
                        if sidebar_visible {
                            Lucide::PanelLeftClose
                        } else {
                            Lucide::PanelLeftOpen
                        },
                        if sidebar_visible {
                            "隐藏侧栏"
                        } else {
                            "显示侧栏"
                        },
                        sidebar_visible,
                    )
                    .clicked()
                    {
                        state.apply(Command::ToggleSidebar);
                    }

                    for (icon, setting, tooltip, active) in [
                        (
                            Lucide::Grid3x3,
                            "网格",
                            if view.grid_enabled {
                                "隐藏网格"
                            } else {
                                "显示网格"
                            },
                            view.grid_enabled,
                        ),
                        (
                            Lucide::ChartScatter,
                            "采样点",
                            if view.sample_markers {
                                "隐藏采样点"
                            } else {
                                "显示采样点"
                            },
                            view.sample_markers,
                        ),
                        (
                            Lucide::Scaling,
                            "Y适配",
                            if view.y_auto_fit {
                                "关闭 Y 轴自适应"
                            } else {
                                "开启 Y 轴自适应"
                            },
                            view.y_auto_fit,
                        ),
                    ] {
                        if toolbar_icon_button(ui, icon, tooltip, active).clicked() {
                            match setting {
                                "网格" => display_options.0 = !display_options.0,
                                "采样点" => display_options.1 = !display_options.1,
                                "Y适配" => display_options.3 = !display_options.3,
                                _ => {}
                            }
                            display_options_changed = true;
                        }
                    }

                    let measurement_mode = x_measurement_mode(ui.ctx(), panel_id);
                    let mut selected_measurement_mode = measurement_mode;
                    let measurement_response = menu_icon_button(
                        ui,
                        Lucide::Ruler,
                        measurement_mode != XMeasurementMode::Off,
                        |menu| {
                            menu.selectable_value(
                                &mut selected_measurement_mode,
                                XMeasurementMode::Time,
                                "时间游标（读取信号值）",
                            );
                            menu.selectable_value(
                                &mut selected_measurement_mode,
                                XMeasurementMode::DeltaTime,
                                "时间差测量（Δt）",
                            );
                            menu.selectable_value(
                                &mut selected_measurement_mode,
                                XMeasurementMode::Off,
                                "关闭测量游标",
                            );
                        },
                    );
                    measurement_response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "X 轴测量游标")
                    });
                    let measurement_label = match measurement_mode {
                        XMeasurementMode::Time => "时间游标",
                        XMeasurementMode::DeltaTime => "时间差测量",
                        XMeasurementMode::Off => "关闭测量",
                    };
                    measurement_response
                        .on_hover_text(format!("X 轴测量游标：{measurement_label}"));
                    if selected_measurement_mode != measurement_mode {
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                x_measurement_mode_id(panel_id),
                                selected_measurement_mode,
                            )
                        });
                        state.apply(Command::ClearMeasurements { panel: panel_id });
                        state.apply(Command::SetCursor {
                            panel: panel_id,
                            time: None,
                        });
                    }

                    if toolbar_icon_button(
                        ui,
                        if view.paused {
                            Lucide::Play
                        } else {
                            Lucide::Pause
                        },
                        if view.paused {
                            "恢复实时并回到最新"
                        } else {
                            "暂停曲线视图"
                        },
                        view.paused,
                    )
                    .clicked()
                    {
                        state.apply(Command::TogglePause {
                            panel: panel_id,
                            latest_secs: latest,
                        });
                    }

                    let follows_latest =
                        matches!(view.x, canscope_app_core::XView::FollowLatest { .. });
                    if toolbar_icon_button(
                        ui,
                        Lucide::Activity,
                        if follows_latest {
                            "已跟随最新数据"
                        } else {
                            "跟随最新数据"
                        },
                        follows_latest,
                    )
                    .clicked()
                    {
                        let span_secs = match view.x {
                            canscope_app_core::XView::FollowLatest { span_secs, .. } => span_secs,
                            canscope_app_core::XView::Manual { lo, hi } => hi - lo,
                        };
                        state.apply(Command::SetFollowLatest {
                            panel: panel_id,
                            span_secs,
                        });
                    }

                    let mut selected_lane_mode = view.lanes;
                    let view_mode_response =
                        menu_icon_button(ui, Lucide::PanelsTopLeft, false, |ui| {
                            ui.selectable_value(
                                &mut selected_lane_mode,
                                LaneMode::Overlay,
                                "叠加视图",
                            );
                            ui.selectable_value(
                                &mut selected_lane_mode,
                                LaneMode::Split,
                                "信号分轨",
                            );
                        });
                    view_mode_response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "视图模式")
                    });
                    view_mode_response.on_hover_text("视图模式");
                    if selected_lane_mode != view.lanes {
                        state.apply(Command::SetLaneMode {
                            panel: panel_id,
                            mode: selected_lane_mode,
                        });
                    }

                    let mut selected_time_format = view.time_format;
                    let time_format_response =
                        menu_icon_button(ui, Lucide::ListClock, false, |ui| {
                            ui.selectable_value(
                                &mut selected_time_format,
                                TimeFormat::RelativeSecs,
                                "相对时间（秒）",
                            );
                            ui.selectable_value(
                                &mut selected_time_format,
                                TimeFormat::RelativeDays,
                                "相对时间（日:时:分:秒）",
                            );
                            ui.selectable_value(
                                &mut selected_time_format,
                                TimeFormat::Absolute,
                                "绝对时间",
                            );
                        });
                    let time_format_tooltip =
                        format!("X 轴时间格式：{}", time_format_label(view.time_format));
                    time_format_response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, &time_format_tooltip)
                    });
                    time_format_response.on_hover_text(&time_format_tooltip);
                    if selected_time_format != view.time_format {
                        state.apply(Command::SetTimeFormat {
                            panel: panel_id,
                            format: selected_time_format,
                        });
                    }

                    if components::icon_button(ui, Lucide::Settings, 14.0, "信号图设置", true)
                        .clicked()
                    {
                        settings_window.open_for(&view);
                    }
                });
            });
    });
    if display_options_changed {
        state.apply(Command::SetChartDisplayOptions {
            panel: panel_id,
            grid_enabled: display_options.0,
            sample_markers: display_options.1,
            snap_to_samples: display_options.2,
            y_auto_fit: display_options.3,
            y_axis_viewport_width: display_options.4,
        });
    }
    if let Some(settings) = settings_window.render(ui.ctx(), settings_window_id) {
        let view = state
            .chart
            .as_ref()
            .map(|chart| chart.view.clone())
            .unwrap_or_default();
        state.apply(Command::SetChartDisplayOptions {
            panel: panel_id,
            grid_enabled: view.grid_enabled,
            sample_markers: view.sample_markers,
            snap_to_samples: settings.snap_to_samples,
            y_auto_fit: view.y_auto_fit,
            y_axis_viewport_width: settings.y_axis_viewport_width,
        });
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(settings_window_id, settings_window));
    next_signals.map(|signals| state.apply(Command::SetChartSignals(signals)))
}

#[derive(Clone, Copy)]
struct ChartSettingsDraft {
    snap_to_samples: bool,
    y_axis_viewport_width: f32,
}

#[derive(Clone, Default)]
struct ChartSettingsWindow {
    open: bool,
    draft: Option<ChartSettingsDraft>,
}

impl ChartSettingsWindow {
    fn open_for(&mut self, view: &ChartViewState) {
        self.open = true;
        self.draft = Some(ChartSettingsDraft {
            snap_to_samples: view.snap_to_samples,
            y_axis_viewport_width: view.y_axis_viewport_width,
        });
    }

    fn render(&mut self, ctx: &egui::Context, id: Id) -> Option<ChartSettingsDraft> {
        let palette = crate::theme::palette(ctx);
        if !self.open {
            return None;
        }
        let Some(draft) = self.draft.as_mut() else {
            self.open = false;
            return None;
        };

        let mut apply = false;
        let mut cancel = false;
        let mut close_button = false;
        let available = (ctx.content_rect().size() - egui::Vec2::splat(24.0)).max(egui::Vec2::ZERO);
        let size = egui::Vec2::new(640.0, 420.0).min(available);
        let modal_response = egui::Modal::new(id.with("modal"))
            .backdrop_color(palette.overlay_bg)
            .frame(
                egui::Frame::new()
                    .fill(palette.bg_secondary)
                    .stroke(egui::Stroke::new(1.0, palette.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;

                ui.horizontal(|header| {
                    header.add_space(14.0);
                    header.heading("信号图设置");
                    header.add_space((header.available_width() - 50.0).max(0.0));
                    if components::icon_button_ghost_with_color(
                        header,
                        Lucide::X,
                        15.0,
                        palette.text_secondary,
                        "关闭",
                        palette.bg_tertiary,
                        egui::Stroke::new(1.0, palette.border),
                    )
                    .clicked()
                    {
                        close_button = true;
                    }
                    header.add_space(8.0);
                });
                ui.separator();

                let body_height = (ui.available_height() - 52.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(168.0, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |nav| {
                            nav.set_min_width(168.0);
                            nav.set_max_width(168.0);
                            nav.set_min_height(body_height);
                            nav.set_max_height(body_height);
                            nav.painter()
                                .rect_filled(nav.max_rect(), 0.0, palette.bg_primary);
                            nav.spacing_mut().item_spacing.y = 3.0;
                            nav.add_space(16.0);
                            nav.add_sized(
                                egui::Vec2::new(148.0, 30.0),
                                egui::Button::new("游标").selected(true),
                            );
                        },
                    );
                    ui.separator();
                    ui.add_space(26.0);
                    ui.allocate_ui_with_layout(
                        egui::Vec2::new(ui.available_width().max(0.0), body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |content| {
                            content.add_space(22.0);
                            render_chart_settings_content(content, draft);
                        },
                    );
                });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if ui.button("恢复默认").clicked() {
                        let defaults = ChartViewState::default();
                        draft.snap_to_samples = defaults.snap_to_samples;
                        draft.y_axis_viewport_width = defaults.y_axis_viewport_width;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("确定").clicked() {
                            apply = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                        ui.add_space(8.0);
                    });
                });
            });

        let result = apply.then_some(*draft);
        if apply || cancel || close_button || modal_response.should_close() {
            self.open = false;
            self.draft = None;
        }
        result
    }
}

fn render_chart_settings_content(ui: &mut Ui, draft: &mut ChartSettingsDraft) {
    let palette = crate::theme::palette(ui.ctx());
    ui.label(
        egui::RichText::new("游标")
            .size(15.0)
            .strong()
            .color(palette.text_primary),
    );
    ui.add_space(18.0);

    ui.checkbox(&mut draft.snap_to_samples, "吸附到采样点");
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(
            "游标放置或拖动时吸附到开始测量时选中信号在可视范围内最近的采样点；未选中时使用主信号。",
        )
        .font(sans_font(11.0, 400))
        .color(palette.text_secondary),
    );
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("可视范围内没有采样点时，游标保留在用户放置的位置。")
            .font(sans_font(11.0, 400))
            .color(palette.text_muted),
    );

    ui.add_space(28.0);
    ui.separator();
    ui.add_space(18.0);
    ui.label(
        egui::RichText::new("坐标轴")
            .size(15.0)
            .strong()
            .color(palette.text_primary),
    );
    ui.add_space(12.0);
    ui.add(egui::Slider::new(&mut draft.y_axis_viewport_width, 40.0..=160.0).text("Y 轴宽度"));
}

fn toolbar_separator(ui: &mut Ui) {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 18.0), Sense::hover());
    ui.painter().line_segment(
        [rect.center_top(), rect.center_bottom()],
        egui::Stroke::new(1.0, palette.border),
    );
}

fn toolbar_icon_button(ui: &mut Ui, icon: Lucide, tooltip: &str, active: bool) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    ui.scope(|ui| {
        if active {
            set_active_toolbar_visuals(ui);
        }
        components::icon_button_with_color(
            ui,
            icon,
            14.0,
            if active {
                palette.accent
            } else {
                palette.text_secondary
            },
            tooltip,
        )
    })
    .inner
}

pub(crate) fn render_statusbar(
    ui: &mut Ui,
    rect: Rect,
    state: &AppState,
    client: &ChartDataClient,
    latest: f64,
    playlist: &[PlaylistEntrySnapshot],
) {
    let palette = crate::theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, palette.border),
    );

    let Some(chart) = state.chart.as_ref() else {
        return;
    };
    let visible: Vec<_> = chart.visible.iter().cloned().collect();
    let selected = chart
        .view
        .primary_signal
        .as_ref()
        .and_then(|key| chart.signals.iter().find(|signal| &signal.key == key))
        .filter(|signal| chart.visible.contains(&signal.key))
        .or_else(|| {
            chart
                .signals
                .iter()
                .find(|signal| chart.visible.contains(&signal.key))
        });
    let time = chart.view.cursor.unwrap_or(latest);
    let sample = selected.and_then(|signal| client.read_at(&signal.key, time));
    let x_label = format_chart_time(
        sample.map_or(time, |sample| sample.timestamp),
        chart.view.time_format,
        playlist,
    );
    let (signal_label, value_label) = selected.map_or_else(
        || ("未选择信号".to_owned(), "无".to_owned()),
        |signal| {
            (
                format!("CAN {} · {}", signal.key.bus_id + 1, signal.name),
                sample.map_or_else(
                    || format!("无 {}", signal.unit),
                    |sample| format!("{:.3} {}", sample.value, signal.unit),
                ),
            )
        },
    );
    let status_rect = rect.shrink2(egui::vec2(10.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(status_rect), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("X:").color(palette.text_secondary));
            ui.label(
                egui::RichText::new(x_label)
                    .font(mono_font(10.0, 400))
                    .color(palette.text_primary),
            );
            ui.separator();
            ui.label(egui::RichText::new("信号值:").color(palette.text_secondary));
            ui.label(egui::RichText::new(signal_label).color(
                selected.map_or(palette.text_secondary, |signal| signal_color(signal.color)),
            ));
            ui.label(
                egui::RichText::new(value_label)
                    .font(mono_font(10.0, 400))
                    .color(palette.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(client.sample_count(&visible).to_string())
                        .font(mono_font(10.0, 400))
                        .color(palette.text_primary),
                );
                ui.label(egui::RichText::new("数据点:").color(palette.text_secondary));
            });
        });
    });
}

fn time_format_label(format: TimeFormat) -> &'static str {
    match format {
        TimeFormat::RelativeSecs => "秒",
        TimeFormat::RelativeDays => "日:时:分:秒",
        TimeFormat::Absolute => "绝对时间",
    }
}

fn ordered_visible(visible: &[SeriesKey], primary: Option<&SeriesKey>) -> Vec<SeriesKey> {
    let mut keys = visible.to_vec();
    if let Some(index) = primary.and_then(|key| keys.iter().position(|visible| visible == key)) {
        keys.swap(0, index);
    }
    keys
}

fn lane_scroll_id(ui: &Ui, panel_id: PanelId) -> Id {
    ui.scope_id().with(("chart-lane-scroll", panel_id.0))
}

fn rect_from_geometry((x, y, width, height): (f32, f32, f32, f32)) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), egui::vec2(width, height))
}

fn chart_area_for_lane_mode(area: (f32, f32, f32, f32), mode: LaneMode) -> (f32, f32, f32, f32) {
    let right_gutter = if mode == LaneMode::Split {
        LANE_SCROLLBAR_GUTTER
    } else {
        0.0
    };
    (area.0, area.1, (area.2 - right_gutter).max(0.0), area.3)
}

fn rect_from_lane(lane: &layout::LaneRect) -> Rect {
    Rect::from_min_size(Pos2::new(lane.x, lane.y), egui::vec2(lane.w, lane.h))
}

fn lane_axis_rect(layout: &layout::LaneLayout, lane: &layout::LaneRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(layout.y_axis.0, lane.y),
        egui::vec2(layout.y_axis.2, lane.h),
    )
}

fn y_axis_tick_rect(axis: Rect) -> Rect {
    let tick_left = axis.left() + Y_AXIS_TICK_LABEL_INSET;
    let tick_right = (axis.right() - LANE_TITLE_WIDTH).max(tick_left);
    Rect::from_min_max(
        Pos2::new(tick_left, axis.top()),
        Pos2::new(tick_right, axis.bottom()),
    )
}

fn lane_axis_viewport(layout: &layout::LaneLayout) -> Rect {
    Rect::from_min_size(
        Pos2::new(layout.y_axis.0, layout.plot.1),
        egui::vec2(layout.y_axis.2, layout.plot.3),
    )
}

#[derive(Clone, Copy)]
struct LaneScrollbarPaint {
    track: Rect,
    thumb: Rect,
    active: bool,
}

fn handle_lane_scrollbar(
    ui: &Ui,
    panel_id: PanelId,
    layout: &layout::LaneLayout,
) -> (f32, Option<LaneScrollbarPaint>) {
    if layout.max_scroll <= 0.0 || layout.plot.3 <= 0.0 {
        return (layout.scroll_offset, None);
    }

    let track = lane_scrollbar_track(layout);
    let scroll_response = ui
        .interact(
            lane_scroll_wheel_area(layout),
            ui.scope_id()
                .with(("chart-lane-scroll-wheel-area", panel_id.0)),
            Sense::hover(),
        )
        .on_hover_text("滚轮滚动分轨信号");
    let thumb_height =
        (track.height() * track.height() / layout.content_height).clamp(20.0, track.height());
    let thumb_travel = (track.height() - thumb_height).max(0.0);
    let thumb_y = track.top()
        + if layout.max_scroll > 0.0 {
            layout.scroll_offset / layout.max_scroll * thumb_travel
        } else {
            0.0
        };
    let thumb = Rect::from_min_size(
        Pos2::new(track.left(), thumb_y),
        egui::vec2(track.width(), thumb_height),
    );
    let thumb_response = ui
        .interact(
            thumb,
            ui.scope_id().with(("chart-lane-scroll-thumb", panel_id.0)),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text("拖动以滚动分轨信号");

    let mut offset = layout.scroll_offset;
    let scroll_delta = ui.input(|input| input.smooth_scroll_delta().y);
    if scroll_response.hovered() && scroll_delta != 0.0 {
        offset -= scroll_delta;
    }
    if thumb_response.dragged() && thumb_travel > 0.0 {
        offset += thumb_response.drag_delta().y / thumb_travel * layout.max_scroll;
    }
    offset = offset.clamp(0.0, layout.max_scroll);
    let updated_thumb_y = track.top() + offset / layout.max_scroll * thumb_travel;
    let updated_thumb = Rect::from_min_size(
        Pos2::new(track.left(), updated_thumb_y),
        egui::vec2(track.width(), thumb_height),
    );

    (
        offset,
        Some(LaneScrollbarPaint {
            track,
            thumb: updated_thumb,
            active: thumb_response.hovered() || thumb_response.dragged(),
        }),
    )
}

fn lane_scrollbar_track(layout: &layout::LaneLayout) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            layout.y_axis.0 + layout.y_axis.2 + LANE_SCROLLBAR_GAP,
            layout.plot.1,
        ),
        egui::vec2(LANE_SCROLLBAR_WIDTH, layout.plot.3),
    )
}

fn lane_scroll_wheel_area(layout: &layout::LaneLayout) -> Rect {
    let track = lane_scrollbar_track(layout);
    Rect::from_min_max(
        Pos2::new(
            layout.y_axis.0 + layout.y_axis.2 - LANE_TITLE_WIDTH,
            layout.plot.1,
        ),
        track.right_bottom(),
    )
}

fn paint_lane_scrollbar(ui: &Ui, scrollbar: Option<LaneScrollbarPaint>) {
    let palette = crate::theme::palette(ui.ctx());
    let Some(scrollbar) = scrollbar else {
        return;
    };
    let painter = ui.painter();
    painter.rect_filled(scrollbar.track, 4.0, palette.border);
    painter.rect_filled(
        scrollbar.thumb,
        4.0,
        if scrollbar.active {
            palette.accent
        } else {
            palette.text_secondary
        },
    );
}

fn render_signal_legend(
    ui: &Ui,
    plot: Rect,
    state: &mut AppState,
    panel_id: PanelId,
    signals: &[canscope_app_core::ChartSignalRef],
    visible: &[SeriesKey],
    primary: Option<&SeriesKey>,
) {
    let painter = ui.painter().with_clip_rect(plot);
    let x = plot.right() - 136.0;
    for (index, signal) in signals
        .iter()
        .filter(|signal| visible.contains(&signal.key))
        .enumerate()
    {
        let row = Rect::from_min_size(
            Pos2::new(x, plot.top() + 8.0 + index as f32 * 16.0),
            egui::vec2(128.0, 16.0),
        )
        .intersect(plot);
        let response = ui.interact(
            row,
            ui.scope_id()
                .with(("chart-primary-signal", panel_id.0, &signal.key)),
            Sense::click(),
        );
        let is_primary = primary == Some(&signal.key);
        let color = signal_color(signal.color);
        let dot_center = row.left_top() + egui::vec2(5.0, 8.0);
        if is_primary {
            painter.circle_filled(dot_center, 4.0, color);
        } else {
            painter.circle_stroke(dot_center, 4.0, egui::Stroke::new(1.0, color));
        }
        painter.text(
            row.left_top() + egui::vec2(12.0, 0.0),
            Align2::LEFT_TOP,
            &signal.name,
            sans_font(11.0, 400),
            color,
        );
        if response.clicked() {
            state.apply(Command::SetPrimarySignal {
                panel: panel_id,
                key: signal.key.clone(),
            });
        }
    }
}

fn render_lane_titles(
    ui: &Ui,
    lane_layout: &layout::LaneLayout,
    state: &mut AppState,
    panel_id: PanelId,
    signals: &[canscope_app_core::ChartSignalRef],
    primary: Option<&SeriesKey>,
) {
    let palette = crate::theme::palette(ui.ctx());
    for lane in &lane_layout.lanes {
        let Some(signal) = signals.iter().find(|signal| signal.key == lane.key) else {
            continue;
        };
        let axis_rect = lane_axis_rect(lane_layout, lane);
        let title_rect = Rect::from_center_size(
            Pos2::new(
                axis_rect.right() - LANE_TITLE_WIDTH * 0.5,
                lane.y + lane.h * 0.5,
            ),
            egui::vec2(LANE_TITLE_WIDTH, lane.h),
        )
        .intersect(axis_rect);
        let response = ui.interact(
            title_rect,
            ui.scope_id()
                .with(("chart-lane-title", panel_id.0, &lane.key)),
            Sense::click(),
        );
        let color = if primary == Some(&lane.key) {
            palette.accent
        } else {
            signal_color(signal.color)
        };
        let galley = ui
            .painter()
            .layout_no_wrap(signal.name.clone(), sans_font(9.0, 500), color);
        let text_position = title_rect.center() - galley.size() * 0.5;
        let text = egui::epaint::TextShape::new(text_position, galley, color)
            .with_angle_and_anchor(-std::f32::consts::FRAC_PI_2, Align2::CENTER_CENTER);
        ui.painter().with_clip_rect(axis_rect).add(text);
        if response.clicked() {
            state.apply(Command::SetPrimarySignal {
                panel: panel_id,
                key: lane.key.clone(),
            });
        }
    }
}

fn create_y_axis_interactions(
    ui: &Ui,
    panel_id: PanelId,
    lane_layout: &layout::LaneLayout,
    scene: &ChartScene,
) -> Vec<YAxisInteraction> {
    lane_layout
        .lanes
        .iter()
        .filter_map(|lane| {
            let lane_scene = scene_lane_for(scene, &lane.key)?;
            let response = ui.interact(
                y_axis_tick_rect(
                    lane_axis_rect(lane_layout, lane).intersect(lane_axis_viewport(lane_layout)),
                ),
                ui.scope_id().with(("chart-y-axis", panel_id.0, &lane.key)),
                Sense::drag(),
            );
            Some(YAxisInteraction {
                response,
                key: lane.key.clone(),
                base_range: lane_scene.y_range,
                lane_top: lane.y,
                lane_height: lane.h,
            })
        })
        .collect()
}

fn scene_lane_for<'a>(
    scene: &'a ChartScene,
    key: &SeriesKey,
) -> Option<&'a crate::chart::scene::LaneScene> {
    scene.lanes.iter().find(|lane| &lane.key == key)
}

fn cursor_snap_key<'a>(
    response: &egui::Response,
    mode: LaneMode,
    lane_layout: &layout::LaneLayout,
    scene: &'a ChartScene,
) -> Option<&'a SeriesKey> {
    if mode == LaneMode::Split
        && let Some(pointer) = response.hover_pos()
    {
        return lane_layout
            .lanes
            .iter()
            .find(|lane| pointer.y >= lane.y && pointer.y <= lane.y + lane.h)
            .and_then(|lane| scene_lane_for(scene, &lane.key).map(|scene_lane| &scene_lane.key));
    }
    scene.lanes.first().map(|lane| &lane.key)
}

fn chart_snap_key(
    enabled: bool,
    response: &egui::Response,
    mode: LaneMode,
    lane_layout: &layout::LaneLayout,
    scene: &ChartScene,
) -> Option<SeriesKey> {
    enabled
        .then(|| cursor_snap_key(response, mode, lane_layout, scene).cloned())
        .flatten()
}

fn lane_y_ndc(lane_top: f32, lane_height: f32, value_fraction: f32) -> f32 {
    let pixel_fraction = lane_top + (1.0 - value_fraction.clamp(0.0, 1.0)) * lane_height;
    1.0 - pixel_fraction * 2.0
}

struct YAxisInteraction {
    response: egui::Response,
    key: SeriesKey,
    base_range: (f64, f64),
    lane_top: f32,
    lane_height: f32,
}

struct ViewInputContext<'a> {
    ui: &'a Ui,
    state: &'a mut AppState,
    panel_id: PanelId,
    latest: f64,
    plot: Rect,
    plot_response: &'a egui::Response,
    x_axis_response: &'a egui::Response,
    y_axes: &'a [YAxisInteraction],
    scene: &'a ChartScene,
    measurement_dragging: bool,
}

fn handle_view_input(context: ViewInputContext<'_>) {
    let ViewInputContext {
        ui,
        state,
        panel_id,
        latest,
        plot,
        plot_response,
        x_axis_response,
        y_axes,
        scene,
        measurement_dragging,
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
    let pan_response = if plot_response.dragged_by(egui::PointerButton::Primary) {
        Some(plot_response)
    } else if x_axis_response.dragged_by(egui::PointerButton::Primary) {
        Some(x_axis_response)
    } else {
        None
    };
    if let Some(response) = pan_response
        && !measurement_dragging
    {
        state.apply(Command::PanX {
            panel: panel_id,
            delta_frac: f64::from(-response.drag_delta().x / plot.width()),
            latest_secs: latest,
        });
    }

    for axis in y_axes {
        if axis.response.hovered()
            && scroll_delta.y != 0.0
            && let Some(pointer) = axis.response.hover_pos()
        {
            let anchor_frac =
                (axis.lane_top + axis.lane_height - pointer.y) as f64 / axis.lane_height as f64;
            state.apply(Command::ZoomY {
                panel: panel_id,
                key: axis.key.clone(),
                base_range: axis.base_range,
                anchor_frac,
                factor: f64::from((-scroll_delta.y * 0.0015).exp()),
            });
        }
        if axis.response.dragged_by(egui::PointerButton::Primary) {
            state.apply(Command::PanY {
                panel: panel_id,
                key: axis.key.clone(),
                base_range: axis.base_range,
                delta_frac: f64::from(-axis.response.drag_delta().y / axis.lane_height),
            });
        }
    }
}

struct MeasurementInputContext<'a> {
    ui: &'a Ui,
    state: &'a mut AppState,
    client: &'a ChartDataClient,
    panel_id: PanelId,
    mode: XMeasurementMode,
    plot: Rect,
    response: &'a egui::Response,
    x_range_ms: (f64, f64),
    snap_key: Option<&'a SeriesKey>,
}

fn handle_measurement_input(context: MeasurementInputContext<'_>) -> bool {
    let MeasurementInputContext {
        ui,
        state,
        client,
        panel_id,
        mode,
        plot,
        response,
        x_range_ms,
        snap_key,
    } = context;
    let drag_id = ui.scope_id().with(("chart-measurement-drag", panel_id.0));
    let mut active_drag = ui
        .ctx()
        .data(|data| data.get_temp::<Option<usize>>(drag_id))
        .flatten();
    if response.secondary_clicked() {
        state.apply(Command::ClearMeasurements { panel: panel_id });
        ui.ctx()
            .data_mut(|data| data.insert_temp(drag_id, None::<usize>));
        return false;
    }
    if response.double_clicked() {
        state.apply(Command::ClearMeasurements { panel: panel_id });
        ui.ctx()
            .data_mut(|data| data.insert_temp(drag_id, None::<usize>));
        return false;
    }

    if response.drag_started_by(egui::PointerButton::Primary) {
        active_drag = response.interact_pointer_pos().and_then(|pointer| {
            let drag_start = pointer - response.drag_delta();
            state.chart.as_ref().and_then(|chart| {
                nearest_measurement_index(plot, x_range_ms, &chart.view.measurements, drag_start.x)
            })
        });
        ui.ctx()
            .data_mut(|data| data.insert_temp(drag_id, active_drag));
    }

    let was_dragging_measurement = active_drag.is_some();
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(index) = active_drag
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let time = time_at_pointer(client, plot, pointer, x_range_ms, snap_key);
        state.apply(Command::MoveMeasurement {
            panel: panel_id,
            index,
            time,
        });
    }

    if response.drag_stopped_by(egui::PointerButton::Primary) {
        active_drag = None;
        ui.ctx()
            .data_mut(|data| data.insert_temp(drag_id, None::<usize>));
    }

    if active_drag.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if mode != XMeasurementMode::Off
        && response.hovered()
        && response.hover_pos().is_some_and(|pointer| {
            state.chart.as_ref().is_some_and(|chart| {
                nearest_measurement_index(plot, x_range_ms, &chart.view.measurements, pointer.x)
                    .is_some()
            })
        })
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if response.clicked_by(egui::PointerButton::Primary)
        && active_drag.is_none()
        && mode != XMeasurementMode::Off
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let time = time_at_pointer(client, plot, pointer, x_range_ms, snap_key);
        let measurements = state.chart.as_ref().map(|chart| &chart.view.measurements);
        let measurement_count = measurements.map_or(0, Vec::len);
        match mode {
            XMeasurementMode::Time if measurement_count > 0 => {
                state.apply(Command::MoveMeasurement {
                    panel: panel_id,
                    index: 0,
                    time,
                });
            }
            XMeasurementMode::Time => {
                state.apply(Command::AddMeasurement {
                    panel: panel_id,
                    time,
                });
            }
            XMeasurementMode::DeltaTime if measurement_count < 2 => {
                state.apply(Command::AddMeasurement {
                    panel: panel_id,
                    time,
                });
            }
            XMeasurementMode::DeltaTime => {
                let index = measurements
                    .and_then(|measurements| {
                        closest_measurement_index(plot, x_range_ms, measurements, pointer.x)
                    })
                    .unwrap_or_default();
                state.apply(Command::MoveMeasurement {
                    panel: panel_id,
                    index,
                    time,
                });
            }
            XMeasurementMode::Off => {}
        }
    }

    was_dragging_measurement || active_drag.is_some()
}

fn nearest_measurement_index(
    plot: Rect,
    x_range_ms: (f64, f64),
    measurements: &[f64],
    pointer_x: f32,
) -> Option<usize> {
    measurements
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let x = layout::map_x(*time * 1000.0, x_range_ms, plot.left(), plot.width());
            (index, (pointer_x - x).abs())
        })
        .filter(|(_, distance)| *distance <= 8.0)
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

fn closest_measurement_index(
    plot: Rect,
    x_range_ms: (f64, f64),
    measurements: &[f64],
    pointer_x: f32,
) -> Option<usize> {
    measurements
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let x = layout::map_x(*time * 1000.0, x_range_ms, plot.left(), plot.width());
            (index, (pointer_x - x).abs())
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

fn time_at_pointer(
    client: &ChartDataClient,
    plot: Rect,
    pointer: Pos2,
    x_range_ms: (f64, f64),
    snap_key: Option<&SeriesKey>,
) -> f64 {
    let range_secs = (x_range_ms.0 / 1000.0, x_range_ms.1 / 1000.0);
    let fraction = ((pointer.x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64;
    let time = range_secs.0 + (range_secs.1 - range_secs.0) * fraction;
    snap_key
        .and_then(|key| client.read_at(key, time).map(|sample| sample.timestamp))
        .unwrap_or(time)
}

fn update_cursor(
    state: &mut AppState,
    client: &ChartDataClient,
    panel_id: PanelId,
    plot: Rect,
    response: &egui::Response,
    x_range_ms: (f64, f64),
    snap_key: Option<&canscope_chartdata::SeriesKey>,
    mode: XMeasurementMode,
) {
    let time = if mode == XMeasurementMode::Time {
        state
            .chart
            .as_ref()
            .and_then(|chart| chart.view.measurements.first().copied())
    } else if response.hovered() {
        response
            .hover_pos()
            .map(|pointer| time_at_pointer(client, plot, pointer, x_range_ms, snap_key))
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

fn paint_measurements(
    ui: &Ui,
    view: &ChartViewState,
    plot: Rect,
    scene: &crate::chart::scene::ChartScene,
    playlist: &[PlaylistEntrySnapshot],
    mode: XMeasurementMode,
) {
    let palette = crate::theme::palette(ui.ctx());
    if mode == XMeasurementMode::Off || view.measurements.is_empty() {
        return;
    }

    let colors = [palette.chart_cyan, palette.chart_orange];
    let painter = ui.painter().with_clip_rect(plot);
    for (index, time) in view.measurements.iter().enumerate() {
        let x = layout::map_x(*time * 1000.0, scene.x_range, plot.left(), plot.width());
        painter.line_segment(
            [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.5, colors[index]),
        );
        let (position, alignment) = if x < plot.center().x {
            (egui::pos2(x + 4.0, plot.top() + 6.0), Align2::LEFT_TOP)
        } else {
            (egui::pos2(x - 4.0, plot.top() + 6.0), Align2::RIGHT_TOP)
        };
        let label = match mode {
            XMeasurementMode::Time => "T",
            XMeasurementMode::DeltaTime if index == 0 => "A",
            XMeasurementMode::DeltaTime => "B",
            XMeasurementMode::Off => continue,
        };
        painter.text(
            position,
            alignment,
            format!(
                "{label} {}",
                format_chart_time(*time, view.time_format, playlist)
            ),
            mono_font(10.0, 400),
            colors[index],
        );
    }

    if mode == XMeasurementMode::DeltaTime && view.measurements.len() == 2 {
        painter.text(
            egui::pos2(plot.center().x, plot.top() + 20.0),
            Align2::CENTER_TOP,
            format!(
                "ΔT {:.3}s",
                (view.measurements[1] - view.measurements[0]).abs()
            ),
            mono_font(11.0, 400),
            palette.text_primary,
        );
    }
    painter.text(
        plot.left_bottom() + egui::vec2(8.0, -6.0),
        Align2::LEFT_BOTTOM,
        "右键清除测量",
        mono_font(9.0, 400),
        palette.text_secondary,
    );
}

fn paint_cursor(
    ui: &Ui,
    state: &AppState,
    client: &ChartDataClient,
    signals: &[canscope_app_core::ChartSignalRef],
    plot: Rect,
    scene: &crate::chart::scene::ChartScene,
    playlist: &[PlaylistEntrySnapshot],
    measurement_mode: XMeasurementMode,
) {
    let palette = crate::theme::palette(ui.ctx());
    let Some(view) = state.chart.as_ref().map(|chart| &chart.view) else {
        return;
    };
    let Some(time) = view.cursor else {
        return;
    };
    let painter = ui.painter().with_clip_rect(plot);
    let x = layout::map_x(time * 1000.0, scene.x_range, plot.left(), plot.width());
    if measurement_mode != XMeasurementMode::Time {
        painter.line_segment(
            [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.0, palette.text_primary),
        );
    }

    let mut lines = vec![format_chart_time(time, view.time_format, playlist)];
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
            .unwrap_or_else(|| "无".to_string());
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
    painter.rect_filled(background, 3.0, palette.overlay_bg);
    painter.text(
        background.left_top() + egui::vec2(5.0, 4.0),
        Align2::LEFT_TOP,
        text,
        mono_font(10.0, 400),
        palette.text_secondary,
    );
}

fn paint_query_error(ui: &mut Ui, rect: Rect, plot_rect: Rect) {
    let palette = crate::theme::palette(ui.ctx());
    ui.painter().text(
        plot_rect.center(),
        Align2::CENTER_CENTER,
        "图表数据查询失败",
        sans_font(14.0, 400),
        palette.text_primary,
    );
    ui.advance_cursor_after_rect(rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use canscope_app_core::{ChartSignalRef, PanelKind, XView};
    use canscope_chartdata::{ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta};
    use egui_kittest::{Harness, kittest::Queryable};
    use parking_lot::RwLock;
    use std::cell::Cell;
    use std::rc::Rc;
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

    fn show_toolbar(ui: &mut Ui, rect: Rect, state: &mut AppState, panel_id: PanelId) {
        let mut sidebar_state = SidebarState::default();
        let _ = render_toolbar(ui, rect, state, panel_id, 120.0, &mut sidebar_state);
    }

    fn input_scene() -> crate::chart::scene::ChartScene {
        crate::chart::scene::ChartScene {
            x_range: (60_000.0, 120_000.0),
            plot_size: (200.0, 100.0),
            lanes: Vec::new(),
            revision: 1,
            layout_revision: 0,
        }
    }

    #[test]
    fn scene_lane_lookup_matches_keys_independently_of_order() {
        let first = SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "first".into(),
        };
        let second = SeriesKey {
            signal_name: "second".into(),
            ..first.clone()
        };
        let scene = ChartScene {
            lanes: vec![
                crate::chart::scene::LaneScene {
                    key: second.clone(),
                    y_range: (0.0, 1.0),
                    series: Vec::new(),
                },
                crate::chart::scene::LaneScene {
                    key: first.clone(),
                    y_range: (0.0, 1.0),
                    series: Vec::new(),
                },
            ],
            ..input_scene()
        };

        assert_eq!(scene_lane_for(&scene, &first).unwrap().key, first);
    }

    #[test]
    fn split_lane_title_click_selects_the_primary_signal() {
        let (mut state, panel_id) = chart_state();
        let keys = ["first", "second"].map(|name| SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: name.into(),
        });
        let signals: Vec<ChartSignalRef> = keys
            .iter()
            .map(|key| ChartSignalRef {
                key: key.clone(),
                name: key.signal_name.to_string(),
                unit: "V".into(),
                color: [255, 0, 0, 255],
            })
            .collect();
        state.apply(Command::SetChartSignals(signals.clone()));
        state.apply(Command::SetLaneMode {
            panel: panel_id,
            mode: LaneMode::Split,
        });
        let lane_layout =
            layout::compute_lanes((0.0, 0.0, 320.0, 120.0), &keys, LaneMode::Split, 0.0);
        let click_pos = Pos2::new(
            lane_layout.y_axis.0 + lane_layout.y_axis.2 - 8.0,
            lane_layout.lanes[1].y + 8.0,
        );
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            render_lane_titles(
                ui,
                &lane_layout,
                &mut state,
                panel_id,
                &signals,
                Some(&keys[0]),
            )
        });

        harness.hover_at(click_pos);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        assert_eq!(
            state.chart.as_ref().unwrap().view.primary_signal,
            Some(keys[1].clone())
        );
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
        let x_axis = Rect::from_min_size(Pos2::new(0.0, 100.0), egui::vec2(200.0, 22.0));
        let x_axis_response = ui.interact(
            x_axis,
            ui.scope_id().with("test-x-axis"),
            Sense::click_and_drag(),
        );
        let y_response = ui.interact(
            y_axis_tick_rect(y_axis),
            ui.scope_id().with("test-y-axis"),
            Sense::drag(),
        );
        let y_axes = y_key
            .map(|key| {
                vec![YAxisInteraction {
                    response: y_response,
                    key: key.clone(),
                    base_range: (0.0, 10.0),
                    lane_top: 0.0,
                    lane_height: 100.0,
                }]
            })
            .unwrap_or_default();
        handle_view_input(ViewInputContext {
            ui,
            state,
            panel_id,
            latest: 120.0,
            plot,
            plot_response: &plot_response,
            x_axis_response: &x_axis_response,
            y_axes: &y_axes,
            scene: &input_scene(),
            measurement_dragging: false,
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
            XMeasurementMode::Off,
        );
    }

    fn show_measurement_input(
        ui: &Ui,
        state: &mut AppState,
        client: &ChartDataClient,
        panel_id: PanelId,
        mode: XMeasurementMode,
        snap_key: Option<&SeriesKey>,
    ) {
        let plot = Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 100.0));
        let response = ui.interact(
            plot,
            ui.scope_id().with("test-measurement-plot"),
            Sense::click_and_drag(),
        );
        let x_axis = Rect::from_min_size(Pos2::new(0.0, 100.0), egui::vec2(200.0, 22.0));
        let x_axis_response = ui.interact(
            x_axis,
            ui.scope_id().with("test-measurement-x-axis"),
            Sense::click_and_drag(),
        );
        let scene = input_scene();
        let measurement_dragging = handle_measurement_input(MeasurementInputContext {
            ui,
            state,
            client,
            panel_id,
            mode,
            plot,
            response: &response,
            x_range_ms: (60_000.0, 120_000.0),
            snap_key,
        });
        handle_view_input(ViewInputContext {
            ui,
            state,
            panel_id,
            latest: 120.0,
            plot,
            plot_response: &response,
            x_axis_response: &x_axis_response,
            y_axes: &[],
            scene: &scene,
            measurement_dragging,
        });
        update_cursor(
            state,
            client,
            panel_id,
            plot,
            &response,
            (60_000.0, 120_000.0),
            snap_key,
            mode,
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
    fn lane_scroll_wheel_works_right_of_the_y_axis_tick_column() {
        let (_, panel_id) = chart_state();
        let visible = (0..5)
            .map(|index| SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: format!("signal-{index}").into(),
            })
            .collect::<Vec<_>>();
        let offset = Rc::new(Cell::new(0.0));
        let observed_offset = Rc::clone(&offset);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                let layout = layout::compute_lanes(
                    (0.0, 0.0, 100.0, 100.0),
                    &visible,
                    LaneMode::Split,
                    observed_offset.get(),
                );
                observed_offset.set(handle_lane_scrollbar(ui, panel_id, &layout).0);
            });

        harness.hover_at(Pos2::new(108.0, 50.0));
        harness.step();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -30.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        assert!(offset.get() > 0.0);

        let track_offset = offset.get();
        harness.hover_at(Pos2::new(90.0, 50.0));
        harness.step();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -30.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        let title_area_offset = offset.get();
        assert!(title_area_offset > track_offset);

        harness.hover_at(Pos2::new(80.0, 50.0));
        harness.step();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -30.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        assert_eq!(offset.get(), title_area_offset);
    }

    #[test]
    fn lane_scroll_thumb_can_be_dragged() {
        let (_, panel_id) = chart_state();
        let visible = (0..5)
            .map(|index| SeriesKey {
                bus_id: 0,
                can_id: 1,
                is_extended: false,
                signal_name: format!("signal-{index}").into(),
            })
            .collect::<Vec<_>>();
        let offset = Rc::new(Cell::new(0.0));
        let observed_offset = Rc::clone(&offset);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                let layout = layout::compute_lanes(
                    (0.0, 0.0, 100.0, 100.0),
                    &visible,
                    LaneMode::Split,
                    observed_offset.get(),
                );
                observed_offset.set(handle_lane_scrollbar(ui, panel_id, &layout).0);
            });
        let start = Pos2::new(108.0, 12.0);
        let end = Pos2::new(108.0, 80.0);

        harness.hover_at(start);
        harness.step();
        harness.drag_at(start);
        harness.step();
        harness.hover_at(end);
        harness.step();
        harness.drop_at(end);
        harness.step();

        assert!(offset.get() > 0.0);
    }

    #[test]
    fn split_lanes_reserve_a_scrollbar_gutter_outside_the_y_axis() {
        let panel_area = (0.0, 0.0, 500.0, 200.0);
        let split_area = chart_area_for_lane_mode(panel_area, LaneMode::Split);
        let visible = vec![SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: "signal".into(),
        }];
        let split_layout = layout::compute_lanes_with_axis_width(
            split_area,
            &visible,
            LaneMode::Split,
            0.0,
            layout::Y_AXIS_WIDTH,
        );
        let lane = &split_layout.lanes[0];
        let axis_rect = lane_axis_rect(&split_layout, lane);
        let track = lane_scrollbar_track(&split_layout);
        let scroll_area = lane_scroll_wheel_area(&split_layout);

        assert_eq!(axis_rect.width(), layout::Y_AXIS_WIDTH);
        assert_eq!(
            track.left() - split_layout.y_axis.0 - split_layout.y_axis.2,
            4.0
        );
        assert_eq!(track.right(), panel_area.0 + panel_area.2);
        assert_eq!(scroll_area.left(), axis_rect.right() - LANE_TITLE_WIDTH);
        assert_eq!(scroll_area.right(), panel_area.0 + panel_area.2);
        assert_eq!(
            chart_area_for_lane_mode(panel_area, LaneMode::Overlay),
            panel_area
        );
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
    fn x_axis_drag_pans_the_manual_range() {
        let (mut state, panel_id) = chart_state();
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_view_input(ui, &mut state, panel_id, None));
        let start = Pos2::new(100.0, 110.0);
        let end = Pos2::new(80.0, 110.0);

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
    fn y_axis_title_area_wheel_does_not_zoom_the_axis() {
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

        harness.hover_at(Pos2::new(240.0, 50.0));
        harness.step();
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        drop(harness);

        assert!(state.chart.as_ref().unwrap().view.y.0.get(&key).is_none());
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
    fn split_measurement_snaps_to_the_hovered_lane_signal() {
        let (mut state, panel_id) = chart_state();
        let keys = ["first", "second"].map(|name| SeriesKey {
            bus_id: 0,
            can_id: 1,
            is_extended: false,
            signal_name: name.into(),
        });
        let signals: Vec<ChartSignalRef> = keys
            .iter()
            .map(|key| ChartSignalRef {
                key: key.clone(),
                name: key.signal_name.to_string(),
                unit: "V".into(),
                color: [255, 0, 0, 255],
            })
            .collect();
        state.apply(Command::SetChartSignals(signals));
        state.apply(Command::SetLaneMode {
            panel: panel_id,
            mode: LaneMode::Split,
        });
        let store = Arc::new(RwLock::new(ChartDataStore::new(MemoryBudget::with_limit(
            1024 * 1024,
        ))));
        for key in &keys {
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
        }
        store
            .write()
            .append_batch(&[
                (keys[0].clone(), vec![(70.0, 1.0f32)]),
                (keys[1].clone(), vec![(90.0, 2.0f32)]),
            ])
            .unwrap();
        let client = ChartDataClient::new(store, Vec::new(), None);
        let lane_layout =
            layout::compute_lanes((0.0, 0.0, 320.0, 120.0), &keys, LaneMode::Split, 0.0);
        let plot = rect_from_geometry(lane_layout.plot);
        let scene = ChartScene {
            lanes: keys
                .iter()
                .map(|key| crate::chart::scene::LaneScene {
                    key: key.clone(),
                    y_range: (0.0, 1.0),
                    series: Vec::new(),
                })
                .collect(),
            ..input_scene()
        };
        let pointer = Pos2::new(100.0, lane_layout.lanes[1].y + 10.0);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            let response = ui.interact(
                plot,
                ui.scope_id().with("split-measurement-plot"),
                Sense::click_and_drag(),
            );
            let snap_key = cursor_snap_key(&response, LaneMode::Split, &lane_layout, &scene);
            handle_measurement_input(MeasurementInputContext {
                ui,
                state: &mut state,
                client: &client,
                panel_id,
                mode: XMeasurementMode::DeltaTime,
                plot,
                response: &response,
                x_range_ms: (60_000.0, 120_000.0),
                snap_key,
            });
        });

        harness.hover_at(pointer);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: pointer,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: pointer,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        assert_eq!(state.chart.as_ref().unwrap().view.measurements, vec![90.0]);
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
    fn measurement_click_snaps_to_nearest_sample() {
        let (mut state, panel_id) = chart_state();
        let (client, key) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::Time,
                Some(&key),
            )
        });
        let point = Pos2::new(100.0, 50.0);

        harness.hover_at(point);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        let view = &state.chart.as_ref().unwrap().view;
        assert_eq!(view.measurements, vec![91.0]);
        assert_eq!(view.cursor, Some(91.0));
    }

    #[test]
    fn dragging_measurement_moves_marker_without_pan() {
        let (mut state, panel_id) = chart_state();
        state.chart.as_mut().unwrap().view.measurements.push(90.0);
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::DeltaTime,
                None,
            )
        });
        let start = Pos2::new(100.0, 50.0);
        let end = Pos2::new(120.0, 50.0);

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
        assert!((view.measurements[0] - 96.0).abs() < 1e-5);
        assert!(matches!(view.x, XView::FollowLatest { .. }));
    }

    #[test]
    fn measurement_cursor_icon_changes_for_hover_and_drag() {
        let (mut state, panel_id) = chart_state();
        state.chart.as_mut().unwrap().view.measurements.push(90.0);
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::DeltaTime,
                None,
            )
        });
        let start = Pos2::new(100.0, 50.0);
        let end = Pos2::new(120.0, 50.0);

        harness.hover_at(start);
        harness.run();
        assert_eq!(
            harness.output().platform_output.cursor_icon,
            egui::CursorIcon::Grab
        );

        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        assert_eq!(
            harness.output().platform_output.cursor_icon,
            egui::CursorIcon::Grabbing
        );

        harness.drop_at(end);
        harness.run();
        drop(harness);
    }

    #[test]
    fn right_click_clears_measurements() {
        let (mut state, panel_id) = chart_state();
        state.chart.as_mut().unwrap().view.measurements = vec![90.0, 100.0];
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::Off,
                None,
            )
        });
        let point = Pos2::new(100.0, 50.0);

        harness.hover_at(point);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        assert!(state.chart.as_ref().unwrap().view.measurements.is_empty());
    }

    #[test]
    fn double_click_resets_view_and_clears_measurements() {
        let (mut state, panel_id) = chart_state();
        state.apply(Command::SetManualX {
            panel: panel_id,
            lo: 10.0,
            hi: 20.0,
        });
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder()
            .with_step_dt(0.01)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                show_measurement_input(
                    ui,
                    &mut state,
                    &client,
                    panel_id,
                    XMeasurementMode::DeltaTime,
                    None,
                )
            });
        let point = Pos2::new(100.0, 50.0);

        harness.hover_at(point);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();

        harness.hover_at(point);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        let view = &state.chart.as_ref().unwrap().view;
        assert!(view.measurements.is_empty());
        assert!(matches!(view.x, XView::FollowLatest { .. }));
    }

    #[test]
    fn pause_button_updates_view_state() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("暂停曲线视图").click();
        harness.run();
        drop(harness);

        assert!(state.chart.as_ref().unwrap().view.paused);
    }

    #[test]
    fn chart_display_menu_updates_persisted_options() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("隐藏网格").click();
        harness.run();
        drop(harness);

        assert!(!state.chart.as_ref().unwrap().view.grid_enabled);
        assert!(state.session.project.dirty);
    }

    #[test]
    fn measurement_menu_selects_modes_and_clears_existing_cursors() {
        let (mut state, panel_id) = chart_state();
        let view = &mut state.chart.as_mut().unwrap().view;
        view.measurements = vec![90.0, 100.0];
        view.cursor = Some(90.0);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("X 轴测量游标").click();
        harness.run();
        harness.get_by_label("时间游标（读取信号值）").click();
        harness.run();
        assert_eq!(
            x_measurement_mode(&harness.ctx, panel_id),
            XMeasurementMode::Time
        );
        harness.get_by_label("X 轴测量游标").click();
        harness.run();
        harness.get_by_label("时间差测量（Δt）").click();
        harness.run();
        assert_eq!(
            x_measurement_mode(&harness.ctx, panel_id),
            XMeasurementMode::DeltaTime
        );
        harness.get_by_label("X 轴测量游标").click();
        harness.run();
        harness.get_by_label("关闭测量游标").click();
        harness.run();
        assert_eq!(
            x_measurement_mode(&harness.ctx, panel_id),
            XMeasurementMode::Off
        );
        drop(harness);
        let view = &state.chart.as_ref().unwrap().view;
        assert!(view.measurements.is_empty());
        assert_eq!(view.cursor, None);
    }

    #[test]
    fn chart_settings_dialog_applies_on_confirm_and_discards_on_cancel() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("信号图设置").click();
        harness.run();
        let _ = harness.get_by_role_and_label(egui::Role::Button, "游标");
        let _ = harness.get_by_role_and_label(egui::Role::Label, "坐标轴");
        harness.get_by_label("吸附到采样点").click();
        harness.run();
        harness.get_by_label("取消").click();
        harness.run();
        drop(harness);
        assert!(state.chart.as_ref().unwrap().view.snap_to_samples);

        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));
        harness.get_by_label("信号图设置").click();
        harness.run();
        harness.get_by_label("吸附到采样点").click();
        harness.run();
        harness.get_by_label("确定").click();
        harness.run();
        drop(harness);

        assert!(!state.chart.as_ref().unwrap().view.snap_to_samples);
        assert!(state.session.project.dirty);
    }

    #[test]
    fn chart_settings_dialog_restores_default_values() {
        let (mut state, panel_id) = chart_state();
        let view = &mut state.chart.as_mut().unwrap().view;
        view.snap_to_samples = false;
        view.y_axis_viewport_width = 120.0;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("信号图设置").click();
        harness.run();
        let _ = harness.get_by_role_and_label(egui::Role::Slider, "Y 轴宽度");
        harness.get_by_label("恢复默认").click();
        harness.run();
        harness.get_by_label("确定").click();
        harness.run();
        drop(harness);

        let defaults = ChartViewState::default();
        let view = &state.chart.as_ref().unwrap().view;
        assert!(view.snap_to_samples);
        assert_eq!(view.y_axis_viewport_width, defaults.y_axis_viewport_width);
    }

    #[test]
    fn follow_button_clears_pause_and_preserves_manual_span() {
        let (mut state, panel_id) = chart_state();
        state.chart.as_mut().unwrap().view.paused = true;
        state.chart.as_mut().unwrap().view.x = XView::Manual { lo: 30.0, hi: 60.0 };
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("跟随最新数据").click();
        harness.run();
        drop(harness);

        assert!(!state.chart.as_ref().unwrap().view.paused);
        assert_eq!(
            state.chart.as_ref().unwrap().view.x,
            XView::FollowLatest {
                span_secs: 30.0,
                padding_secs: 0.0,
            }
        );
        assert_eq!(
            state.chart.as_ref().unwrap().view.x_range(120.0),
            (90.0, 120.0)
        );
        assert_eq!(
            state.chart.as_ref().unwrap().view.x_range(125.0),
            (95.0, 125.0)
        );
    }

    #[test]
    fn time_format_menu_selects_absolute_format() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("X 轴时间格式：秒").click();
        harness.run();
        harness.get_by_label("绝对时间").click();
        harness.run();
        drop(harness);

        assert_eq!(
            state.chart.as_ref().unwrap().view.time_format,
            TimeFormat::Absolute
        );
    }

    #[test]
    fn time_measurement_replaces_its_cursor_and_keeps_signal_readout_pinned() {
        let (mut state, panel_id) = chart_state();
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::Time,
                None,
            )
        });

        harness.hover_at(Pos2::new(100.0, 50.0));
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: Pos2::new(100.0, 50.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: Pos2::new(100.0, 50.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.hover_at(Pos2::new(150.0, 50.0));
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: Pos2::new(150.0, 50.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: Pos2::new(150.0, 50.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        let view = &state.chart.as_ref().unwrap().view;
        assert_eq!(view.measurements, vec![105.0]);
        assert_eq!(view.cursor, Some(105.0));
    }

    #[test]
    fn delta_measurement_places_two_cursors_and_repositions_the_nearest() {
        let (mut state, panel_id) = chart_state();
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::DeltaTime,
                None,
            )
        });

        for point in [
            Pos2::new(100.0, 50.0),
            Pos2::new(120.0, 50.0),
            Pos2::new(180.0, 50.0),
        ] {
            harness.hover_at(point);
            harness.run();
            harness.event(egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
            harness.event(egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
        }
        drop(harness);

        let measurements = &state.chart.as_ref().unwrap().view.measurements;
        assert_eq!(measurements.len(), 2);
        assert!((measurements[0] - 90.0).abs() < 1e-5);
        assert!((measurements[1] - 114.0).abs() < 1e-5);
    }

    #[test]
    fn measurement_click_does_nothing_when_mode_is_off() {
        let (mut state, panel_id) = chart_state();
        let (client, _) = chart_client_with_sample();
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_measurement_input(
                ui,
                &mut state,
                &client,
                panel_id,
                XMeasurementMode::Off,
                None,
            )
        });
        let point = Pos2::new(100.0, 50.0);

        harness.hover_at(point);
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        drop(harness);

        assert!(state.chart.as_ref().unwrap().view.measurements.is_empty());
    }

    #[test]
    fn lane_mode_button_toggles_overlay_and_split() {
        let (mut state, panel_id) = chart_state();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 40.0));
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));

        harness.get_by_label("视图模式").click();
        harness.run();
        harness.get_by_label("信号分轨").click();
        harness.run();
        drop(harness);
        assert_eq!(state.chart.as_ref().unwrap().view.lanes, LaneMode::Split);

        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(|ui| show_toolbar(ui, rect, &mut state, panel_id));
        harness.get_by_label("视图模式").click();
        harness.run();
        harness.get_by_label("叠加视图").click();
        harness.run();
        drop(harness);
        assert_eq!(state.chart.as_ref().unwrap().view.lanes, LaneMode::Overlay);
    }

    #[test]
    fn lod_y_coordinates_are_mapped_into_their_lane() {
        assert_eq!(lane_y_ndc(0.25, 0.5, 1.0), 0.5);
        assert_eq!(lane_y_ndc(0.25, 0.5, 0.0), -0.5);
        assert_eq!(lane_y_ndc(0.25, 0.5, -2.0), -0.5);
    }
}
