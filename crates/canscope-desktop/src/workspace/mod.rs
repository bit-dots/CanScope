pub mod geometry;

use crate::data::client::ChartDataClient;
use crate::data::session_runtime::SessionRuntime;
use crate::theme::sans_font;
use crate::ui::chart_sidebar::SidebarState;
use crate::ui::components;
use crate::ui::frame_table::FrameTableState;
use crate::ui::playback::PlaybackPanelState;
use crate::ui::resource::ResourcePanelState;
use canscope_app_core::{
    AppState, ChartSignalRef, Event, PanelId, PanelKind, PanelRect, SnapState,
};
use egui::{Align2, Area, Id, LayerId, Order, Pos2, Sense, Ui};
use egui_lucide::Lucide;

use geometry::{
    DragDelta, PANEL_TITLE_BAR_HEIGHT, ResizeDirection, SnapTarget, apply_snap,
    constrain_title_bar_visibility, drag_to, resize, resolve_snap_target, restore_from_max,
};
use wgpu::TextureFormat;

pub fn render(
    root: &mut Ui,
    state: &mut AppState,
    detached_frame_monitor: &mut Option<PanelId>,
    chart_client: &mut ChartDataClient,
    session: &SessionRuntime,
    frame_table_state: &mut FrameTableState,
    playback_panel_state: &mut PlaybackPanelState,
    resource_panel_state: &mut ResourcePanelState,
    sidebar_state: &mut SidebarState,
    signals: &[ChartSignalRef],
    available_signal_groups: &[canscope_app_core::DbcSignalGroup],
    available_dbc_network_messages: &[canscope_app_core::DbcNetworkMessage],
    dbc_error: Option<&str>,
    latest: f64,
    target_format: TextureFormat,
) -> Vec<Event> {
    let palette = crate::theme::palette(root.ctx());
    let mut events = Vec::new();
    if let Some(panel_id) = *detached_frame_monitor
        && state
            .panels
            .iter()
            .find(|panel| panel.id == panel_id)
            .is_none_or(|panel| !panel.visible)
    {
        root.ctx().send_viewport_cmd_to(
            frame_monitor_viewport_id(panel_id),
            egui::ViewportCommand::Close,
        );
        *detached_frame_monitor = None;
    }
    render_minimized_panel_taskbar(root, state);
    if !state
        .panels
        .iter()
        .any(|panel| panel.kind == PanelKind::Chart && panel.visible && !panel.minimized)
    {
        chart_client.release_pin();
    }

    let workspace_rect = workspace_rect(root);
    state.workspace = workspace_rect;
    paint_workspace_background(root, workspace_rect, palette);
    let mut changed_rects = Vec::new();
    for panel in &state.panels {
        if Some(panel.id) == *detached_frame_monitor {
            continue;
        }
        if panel.snap == canscope_app_core::SnapState::Maximized {
            if panel.rect != workspace_rect {
                changed_rects.push((panel.id, workspace_rect));
            }
            continue;
        }
        if panel.kind == PanelKind::Resource && panel.snap == canscope_app_core::SnapState::Left {
            let width = panel
                .rect
                .width
                .clamp(panel.min_size.width, 400.0)
                .min(workspace_rect.width);
            let anchored = PanelRect::new(
                workspace_rect.x,
                workspace_rect.y,
                width,
                workspace_rect.height,
            );
            if panel.rect != anchored {
                changed_rects.push((panel.id, anchored));
            }
            continue;
        }
        let width = panel
            .rect
            .width
            .max(panel.min_size.width)
            .min(workspace_rect.width);
        let height = panel
            .rect
            .height
            .max(panel.min_size.height)
            .min(workspace_rect.height);
        let clamped = constrain_title_bar_visibility(
            PanelRect::new(panel.rect.x, panel.rect.y, width, height),
            workspace_rect,
        );
        if panel.rect != clamped {
            changed_rects.push((panel.id, clamped));
        }
    }
    for (id, rect) in changed_rects {
        state.apply(canscope_app_core::Command::SetPanelRect { id, rect });
    }

    let pointer_press_pos = root.ctx().input(|input| {
        input
            .pointer
            .button_pressed(egui::PointerButton::Primary)
            .then(|| input.pointer.interact_pos())
            .flatten()
    });
    if let Some(pos) = pointer_press_pos
        && let Some(panel_id) = panel_at_pointer(&root.ctx(), state, pos)
    {
        state.apply(canscope_app_core::Command::FocusPanel(panel_id));
    }

    let mut z_ordered: Vec<_> = state
        .panels
        .iter()
        .filter(|panel| panel.visible && Some(panel.id) != *detached_frame_monitor)
        .cloned()
        .collect();
    z_ordered.sort_by_key(|panel| panel.z);
    if let Some(top_panel) = z_ordered.iter().rev().find(|panel| !panel.minimized) {
        raise_panel_layer(&root.ctx(), top_panel.id);
    }
    let mut snap_preview = None;
    let playback_snapshot = state.session.playback.clone();
    let playback_mode = session.playback_mode();
    let loop_scope = session.loop_scope();
    let dbc_resources = session.dbc_resources();
    let dbc_resource_messages = session.dbc_resource_messages();
    let dbc_resource_nodes = session.dbc_resource_nodes();
    let channel_bindings = session.channel_bindings();
    let dbc_conflict = session.dbc_conflict_policy();
    let playlist_entries = session.playlist_entries();
    let start_time = state.session.source_meta.start_time.clone();
    let decode_revision = session.decode_revision();

    for panel in z_ordered {
        if panel.minimized {
            continue;
        }

        let rect = app_rect_to_egui(panel.rect);
        let title = panel.title.clone();
        let panel_id = panel.id;
        let min_size = panel.min_size;
        let area_id = panel_area_id(panel_id);

        Area::new(area_id)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(root, |ui| {
                set_panel_clip(ui, rect, workspace_rect);
                ui.allocate_ui(rect.size(), |ui| {
                    let frame = egui::Frame::new()
                        .fill(palette.bg_secondary)
                        .stroke(egui::Stroke::new(1.0, palette.border))
                        .corner_radius(0.0)
                        .inner_margin(0.0);
                    frame.show(ui, |ui| {
                        ui.take_available_space();
                        let item_spacing_y = ui.spacing().item_spacing.y;
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let title_bar = ui.allocate_rect(
                            egui::Rect::from_min_size(
                                ui.cursor().min,
                                egui::vec2(ui.available_width(), PANEL_TITLE_BAR_HEIGHT),
                            ),
                            Sense::click_and_drag(),
                        );
                        ui.spacing_mut().item_spacing.y = item_spacing_y;
                        ui.painter()
                            .rect_filled(title_bar.rect, 0.0, palette.bg_secondary);
                        ui.painter().line_segment(
                            [title_bar.rect.left_bottom(), title_bar.rect.right_bottom()],
                            egui::Stroke::new(1.0, palette.border),
                        );
                        let panel_icon = panel_icon(panel.kind);
                        ui.put(
                            egui::Rect::from_center_size(
                                title_bar.rect.left_center() + egui::vec2(18.0, 0.0),
                                egui::vec2(16.0, 16.0),
                            ),
                            components::icon_with_color(panel_icon, 16.0, palette.text_primary),
                        );
                        ui.painter().text(
                            title_bar.rect.left_center() + egui::vec2(34.0, 0.0),
                            Align2::LEFT_CENTER,
                            &title,
                            sans_font(12.0, 600),
                            palette.text_primary,
                        );

                        let close_id = Id::unique(("close", panel_id.0));
                        let close_rect = egui::Rect::from_center_size(
                            title_bar.rect.right_center() - egui::vec2(18.0, 0.0),
                            egui::vec2(22.0, 22.0),
                        );
                        let close_response = ui.interact(close_rect, close_id, Sense::click());
                        if close_response.hovered() {
                            ui.painter()
                                .rect_filled(close_rect, 3.0, palette.bg_tertiary);
                        }
                        if close_response.has_focus() {
                            ui.painter().rect_stroke(
                                close_rect.expand(1.0),
                                3.0,
                                egui::Stroke::new(2.0, palette.focus_ring),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.put(close_rect, components::icon(ui, Lucide::X, 16.0));
                        close_response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "关闭面板")
                        });
                        if close_response.clicked() {
                            state.apply(canscope_app_core::Command::ClosePanel(panel_id));
                        }
                        close_response.on_hover_text("关闭面板");

                        let maximized = panel.snap == SnapState::Maximized;
                        let maximize_id = Id::unique(("maximize", panel_id.0));
                        let maximize_rect = egui::Rect::from_center_size(
                            title_bar.rect.right_center() - egui::vec2(42.0, 0.0),
                            egui::vec2(22.0, 22.0),
                        );
                        let maximize_response =
                            ui.interact(maximize_rect, maximize_id, Sense::click());
                        if maximize_response.hovered() {
                            ui.painter()
                                .rect_filled(maximize_rect, 3.0, palette.bg_tertiary);
                        }
                        if maximize_response.has_focus() {
                            ui.painter().rect_stroke(
                                maximize_rect.expand(1.0),
                                3.0,
                                egui::Stroke::new(2.0, palette.focus_ring),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.put(
                            maximize_rect,
                            components::icon(
                                ui,
                                if maximized {
                                    Lucide::Copy
                                } else {
                                    Lucide::Square
                                },
                                14.0,
                            ),
                        );
                        let maximize_label = if maximized {
                            "还原面板"
                        } else {
                            "最大化面板"
                        };
                        maximize_response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, maximize_label)
                        });
                        if maximize_response.clicked() {
                            toggle_maximized(state, panel_id, workspace_rect);
                        }
                        maximize_response.on_hover_text(maximize_label);

                        let minimize_id = Id::unique(("minimize", panel_id.0));
                        let minimize_rect = egui::Rect::from_center_size(
                            title_bar.rect.right_center() - egui::vec2(66.0, 0.0),
                            egui::vec2(22.0, 22.0),
                        );
                        let minimize_response =
                            ui.interact(minimize_rect, minimize_id, Sense::click());
                        if minimize_response.hovered() {
                            ui.painter()
                                .rect_filled(minimize_rect, 3.0, palette.bg_tertiary);
                        }
                        if minimize_response.has_focus() {
                            ui.painter().rect_stroke(
                                minimize_rect.expand(1.0),
                                3.0,
                                egui::Stroke::new(2.0, palette.focus_ring),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.put(minimize_rect, components::icon(ui, Lucide::Minus, 16.0));
                        minimize_response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "最小化面板")
                        });
                        if minimize_response.clicked() {
                            state.apply(canscope_app_core::Command::SetPanelMinimized {
                                id: panel_id,
                                minimized: true,
                            });
                        }
                        minimize_response.on_hover_text("最小化面板");

                        if panel.kind == PanelKind::FrameMonitor {
                            let detach_rect = egui::Rect::from_center_size(
                                title_bar.rect.right_center() - egui::vec2(90.0, 0.0),
                                egui::vec2(22.0, 22.0),
                            );
                            let detach_response = panel_titlebar_action(
                                ui,
                                detach_rect,
                                Id::unique(("detach", panel_id.0)),
                                Lucide::PanelTopClose,
                                "弹出为独立窗口",
                            );
                            if detach_response.clicked() {
                                *detached_frame_monitor = Some(panel_id);
                            }
                        }

                        let mut restored_from_snap = false;
                        if title_bar.drag_started()
                            && let Some(pointer) = title_bar
                                .interact_pointer_pos()
                                .or_else(|| ui.ctx().pointer_hover_pos())
                        {
                            restored_from_snap = restore_snapped_panel_for_drag(
                                state,
                                panel_id,
                                pointer,
                                workspace_rect,
                            );
                        }
                        let drag_active = title_bar.dragged();
                        let drag_stopped = title_bar.drag_stopped();
                        let window_focused = ui.ctx().input(|input| input.focused);
                        let snap_candidate_id = panel_area_id(panel_id).with("snap_candidate");
                        if title_bar.drag_started() || !window_focused {
                            ui.ctx()
                                .data_mut(|data| data.remove_temp::<SnapTarget>(snap_candidate_id));
                        }
                        let current_snap_candidate = ui
                            .ctx()
                            .data(|data| data.get_temp::<SnapTarget>(snap_candidate_id));
                        if (drag_active || drag_stopped)
                            && let Some(panel_rect) =
                                state.panel_mut(panel_id).map(|panel| panel.rect)
                        {
                            let delta = if restored_from_snap || !window_focused {
                                egui::Vec2::ZERO
                            } else {
                                title_bar.drag_delta()
                            };
                            let dragged_rect = drag_to(
                                panel_rect,
                                DragDelta {
                                    x: delta.x,
                                    y: delta.y,
                                },
                                workspace_rect,
                            );
                            let pointer = title_bar
                                .interact_pointer_pos()
                                .or_else(|| ui.ctx().pointer_hover_pos());
                            let snap_target = pointer.map_or_else(
                                || current_snap_candidate.unwrap_or(SnapTarget::Floating),
                                |pointer| {
                                    resolve_snap_target(
                                        current_snap_candidate,
                                        pointer.x,
                                        pointer.y,
                                        workspace_rect,
                                    )
                                },
                            );
                            let commit_snap = window_focused
                                && title_bar.drag_stopped_by(egui::PointerButton::Primary);
                            update_panel_drag(
                                state,
                                panel_id,
                                dragged_rect,
                                snap_target,
                                commit_snap,
                                workspace_rect,
                            );
                            if drag_stopped || !window_focused {
                                ui.ctx().data_mut(|data| {
                                    data.remove_temp::<SnapTarget>(snap_candidate_id)
                                });
                            } else if drag_active {
                                if snap_target == SnapTarget::Floating {
                                    ui.ctx().data_mut(|data| {
                                        data.remove_temp::<SnapTarget>(snap_candidate_id)
                                    });
                                } else {
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(snap_candidate_id, snap_target)
                                    });
                                }
                            }
                            if window_focused
                                && drag_active
                                && !commit_snap
                                && let Some(snap) = snap_state_for_target(snap_target)
                            {
                                snap_preview = Some(apply_snap(dragged_rect, snap, workspace_rect));
                            }
                        }
                        if title_bar.double_clicked() {
                            toggle_maximized(state, panel_id, workspace_rect);
                        }
                        title_bar.on_hover_text(&title);

                        match panel.kind {
                            PanelKind::Chart => {
                                let content = ui.available_rect_before_wrap();
                                let toolbar_height = 40.0;
                                let statusbar_height = 24.0;
                                let toolbar_rect = egui::Rect::from_min_size(
                                    content.min,
                                    egui::vec2(content.width(), toolbar_height),
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(toolbar_rect),
                                    |toolbar_ui| {
                                        events.extend(crate::chart::render_toolbar(
                                            toolbar_ui,
                                            toolbar_rect,
                                            state,
                                            panel_id,
                                            latest,
                                            sidebar_state,
                                        ));
                                    },
                                );

                                let body_rect = egui::Rect::from_min_max(
                                    egui::pos2(content.left(), toolbar_rect.bottom()),
                                    egui::pos2(
                                        content.right(),
                                        content.bottom() - statusbar_height,
                                    ),
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(body_rect),
                                    |body_ui| {
                                        if state.ui.sidebar_visible {
                                            body_ui.horizontal(|body_ui| {
                                                let item_spacing = body_ui.spacing().item_spacing.x;
                                                body_ui.spacing_mut().item_spacing.x = 0.0;
                                                body_ui.allocate_ui_with_layout(
                                                    egui::vec2(
                                                        state.ui.sidebar_width,
                                                        body_rect.height(),
                                                    ),
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |sidebar_ui| {
                                                        sidebar_ui.spacing_mut().item_spacing.x =
                                                            item_spacing;
                                                        events.extend(
                                                            crate::ui::chart_sidebar::render(
                                                                sidebar_ui,
                                                                state,
                                                                sidebar_state,
                                                                signals,
                                                                available_signal_groups,
                                                                chart_client,
                                                                latest,
                                                            ),
                                                        );
                                                    },
                                                );
                                                body_ui.spacing_mut().item_spacing.x = item_spacing;
                                                let chart_content =
                                                    body_ui.available_rect_before_wrap();
                                                crate::chart::render_plot(
                                                    body_ui,
                                                    chart_content,
                                                    state,
                                                    chart_client,
                                                    latest,
                                                    target_format,
                                                    panel_id,
                                                    &playlist_entries,
                                                );
                                            });
                                        } else {
                                            events.extend(crate::ui::chart_sidebar::render(
                                                body_ui,
                                                state,
                                                sidebar_state,
                                                signals,
                                                available_signal_groups,
                                                chart_client,
                                                latest,
                                            ));
                                            crate::chart::render_plot(
                                                body_ui,
                                                body_rect,
                                                state,
                                                chart_client,
                                                latest,
                                                target_format,
                                                panel_id,
                                                &playlist_entries,
                                            );
                                        }
                                    },
                                );

                                let statusbar_rect = egui::Rect::from_min_size(
                                    egui::pos2(content.left(), content.bottom() - statusbar_height),
                                    egui::vec2(content.width(), statusbar_height),
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(statusbar_rect),
                                    |statusbar_ui| {
                                        crate::chart::render_statusbar(
                                            statusbar_ui,
                                            statusbar_rect,
                                            state,
                                            chart_client,
                                            latest,
                                            &playlist_entries,
                                        );
                                    },
                                );
                                ui.advance_cursor_after_rect(content);
                            }
                            PanelKind::FrameMonitor => {
                                events.extend(crate::ui::frame_table::render(
                                    ui,
                                    frame_table_state,
                                    state,
                                    session.frame_log(),
                                    session,
                                    decode_revision,
                                    start_time.as_deref(),
                                ));
                            }
                            PanelKind::Playback => {
                                events.extend(crate::ui::playback::render(
                                    ui,
                                    state,
                                    playback_panel_state,
                                    &playback_snapshot,
                                    playback_mode,
                                    loop_scope,
                                    &playlist_entries,
                                ));
                            }
                            PanelKind::Resource => {
                                events.extend(crate::ui::resource::render(
                                    ui,
                                    state,
                                    resource_panel_state,
                                    &channel_bindings,
                                    available_dbc_network_messages,
                                ));
                            }
                            _ => {
                                ui.label("占位面板");
                            }
                        }

                        if panel.snap != SnapState::Maximized {
                            render_resize_handle(
                                ui,
                                state,
                                panel_id,
                                rect,
                                workspace_rect,
                                min_size,
                            );
                        }
                    });
                });
            });
    }
    if let Some(panel_id) = *detached_frame_monitor {
        events.extend(render_detached_frame_monitor(
            root.ctx(),
            panel_id,
            detached_frame_monitor,
            state,
            frame_table_state,
            session,
            decode_revision,
            start_time.as_deref(),
        ));
    }
    if let Some(preview_rect) = snap_preview {
        let painter = root.ctx().layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("workspace-snap-preview"),
        ));
        let rect = app_rect_to_egui(preview_rect);
        painter.rect_filled(
            rect,
            0.0,
            palette.bg_primary + palette.accent.linear_multiply(0.12),
        );
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(2.0, palette.border + palette.accent.linear_multiply(0.4)),
            egui::StrokeKind::Inside,
        );
    }
    events.extend(crate::ui::resource::render_dialogs(
        root.ctx(),
        state,
        resource_panel_state,
        &dbc_resources,
        &channel_bindings,
        dbc_conflict,
        &dbc_resource_messages,
        &dbc_resource_nodes,
        dbc_error,
    ));
    events
}

pub(crate) fn frame_monitor_viewport_id(panel_id: PanelId) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("canscope-frame-monitor", panel_id.0))
}

fn panel_titlebar_action(
    ui: &mut Ui,
    rect: egui::Rect,
    id: Id,
    icon: Lucide,
    label: &'static str,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, palette.bg_tertiary);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            3.0,
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    ui.put(rect, components::icon(ui, icon, 16.0));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label)
}

fn render_detached_frame_monitor(
    ctx: &egui::Context,
    panel_id: PanelId,
    detached_frame_monitor: &mut Option<PanelId>,
    state: &mut AppState,
    frame_table_state: &mut FrameTableState,
    session: &SessionRuntime,
    decode_revision: u64,
    start_time: Option<&str>,
) -> Vec<Event> {
    let Some(panel) = state
        .panels
        .iter()
        .find(|panel| panel.id == panel_id && panel.visible)
        .cloned()
    else {
        *detached_frame_monitor = None;
        ctx.send_viewport_cmd_to(
            frame_monitor_viewport_id(panel_id),
            egui::ViewportCommand::Close,
        );
        return Vec::new();
    };

    let viewport_id = frame_monitor_viewport_id(panel_id);
    let mut builder = egui::ViewportBuilder::default()
        .with_title(panel.title.clone())
        .with_inner_size([panel.rect.width, panel.rect.height])
        .with_min_inner_size([480.0, 240.0])
        .with_decorations(false)
        .with_resizable(true);
    if let Some(outer_rect) = ctx.input(|input| input.viewport().outer_rect) {
        builder = builder.with_position([
            outer_rect.min.x + panel.rect.x,
            outer_rect.min.y + panel.rect.y,
        ]);
    }

    let mut events = Vec::new();
    ctx.show_viewport_immediate(viewport_id, builder, |ui, _class| {
        if ui.input(|input| input.viewport().close_requested()) {
            *detached_frame_monitor = None;
            state.apply(canscope_app_core::Command::ClosePanel(panel_id));
            return;
        }

        let palette = crate::theme::palette(ui.ctx());
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        let frame = egui::Frame::new()
            .fill(palette.bg_secondary)
            .stroke(egui::Stroke::NONE)
            .corner_radius(0.0)
            .inner_margin(egui::Margin::same(1));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let viewport_rect = ui.max_rect();
                frame.show(ui, |ui| {
                    let (title_rect, title_bar) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), PANEL_TITLE_BAR_HEIGHT),
                        Sense::click_and_drag(),
                    );
                    ui.painter()
                        .rect_filled(title_rect, 0.0, palette.bg_secondary);
                    ui.painter().line_segment(
                        [title_rect.left_bottom(), title_rect.right_bottom()],
                        egui::Stroke::new(1.0, palette.border),
                    );
                    ui.put(
                        egui::Rect::from_center_size(
                            title_rect.left_center() + egui::vec2(18.0, 0.0),
                            egui::vec2(16.0, 16.0),
                        ),
                        components::icon_with_color(
                            panel_icon(PanelKind::FrameMonitor),
                            16.0,
                            palette.text_primary,
                        ),
                    );
                    ui.painter().text(
                        title_rect.left_center() + egui::vec2(34.0, 0.0),
                        Align2::LEFT_CENTER,
                        &panel.title,
                        sans_font(12.0, 600),
                        palette.text_primary,
                    );

                    let dock_rect = egui::Rect::from_center_size(
                        title_rect.right_center() - egui::vec2(90.0, 0.0),
                        egui::vec2(22.0, 22.0),
                    );
                    let dock_response = panel_titlebar_action(
                        ui,
                        dock_rect,
                        Id::unique(("dock-frame-monitor", panel_id.0)),
                        Lucide::PanelTopOpen,
                        "停靠回工作区",
                    );
                    if dock_response.clicked() {
                        *detached_frame_monitor = None;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }

                    let minimize_rect = egui::Rect::from_center_size(
                        title_rect.right_center() - egui::vec2(66.0, 0.0),
                        egui::vec2(22.0, 22.0),
                    );
                    let minimize_response = panel_titlebar_action(
                        ui,
                        minimize_rect,
                        Id::unique(("minimize-frame-monitor", panel_id.0)),
                        Lucide::Minus,
                        "最小化窗口",
                    );
                    if minimize_response.clicked() {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }

                    let maximize_rect = egui::Rect::from_center_size(
                        title_rect.right_center() - egui::vec2(42.0, 0.0),
                        egui::vec2(22.0, 22.0),
                    );
                    let maximize_response = panel_titlebar_action(
                        ui,
                        maximize_rect,
                        Id::unique(("maximize-frame-monitor", panel_id.0)),
                        if maximized {
                            Lucide::Copy
                        } else {
                            Lucide::Square
                        },
                        if maximized {
                            "还原窗口"
                        } else {
                            "最大化窗口"
                        },
                    );
                    if maximize_response.clicked() {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }

                    let close_rect = egui::Rect::from_center_size(
                        title_rect.right_center() - egui::vec2(18.0, 0.0),
                        egui::vec2(22.0, 22.0),
                    );
                    let close_response = panel_titlebar_action(
                        ui,
                        close_rect,
                        Id::unique(("close-frame-monitor", panel_id.0)),
                        Lucide::X,
                        "关闭面板",
                    );
                    if close_response.clicked() {
                        *detached_frame_monitor = None;
                        state.apply(canscope_app_core::Command::ClosePanel(panel_id));
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }

                    let control_rects = [dock_rect, minimize_rect, maximize_rect, close_rect];
                    let pointer_over_control =
                        title_bar.interact_pointer_pos().is_some_and(|pointer| {
                            control_rects.iter().any(|rect| rect.contains(pointer))
                        });
                    if title_bar.drag_started() && !pointer_over_control {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if title_bar.double_clicked() && !pointer_over_control {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    title_bar.on_hover_text(&panel.title);

                    let body_rect = ui.available_rect_before_wrap();
                    ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |body_ui| {
                        events.extend(crate::ui::frame_table::render(
                            body_ui,
                            frame_table_state,
                            state,
                            session.frame_log(),
                            session,
                            decode_revision,
                            start_time,
                        ));
                    });
                    render_viewport_resize_handles(ui);
                });
                let border_painter = ui
                    .ctx()
                    .layer_painter(LayerId::new(
                        Order::Foreground,
                        Id::unique(("detached-frame-monitor-border", panel_id.0)),
                    ))
                    .with_clip_rect(viewport_rect);
                let border_rect = viewport_rect.shrink(1.0);
                let border_stroke = egui::Stroke::new(1.0, palette.border);
                border_painter.line_segment(
                    [border_rect.left_top(), border_rect.right_top()],
                    border_stroke,
                );
                border_painter.line_segment(
                    [border_rect.left_top(), border_rect.left_bottom()],
                    border_stroke,
                );
                border_painter.line_segment(
                    [border_rect.right_top(), border_rect.right_bottom()],
                    border_stroke,
                );
                border_painter.line_segment(
                    [border_rect.left_bottom(), border_rect.right_bottom()],
                    border_stroke,
                );
            });
    });
    events
}

fn render_viewport_resize_handles(ui: &mut Ui) {
    let rect = ui.max_rect();
    let edge = 6.0;
    let corner = 12.0;
    let handles = [
        (
            egui::ResizeDirection::North,
            egui::Rect::from_min_max(
                rect.left_top() + egui::vec2(corner, 0.0),
                rect.right_top() + egui::vec2(-corner, edge),
            ),
        ),
        (
            egui::ResizeDirection::South,
            egui::Rect::from_min_max(
                rect.left_bottom() + egui::vec2(corner, -edge),
                rect.right_bottom() + egui::vec2(-corner, 0.0),
            ),
        ),
        (
            egui::ResizeDirection::West,
            egui::Rect::from_min_max(
                rect.left_top() + egui::vec2(0.0, corner),
                rect.left_bottom() + egui::vec2(edge, -corner),
            ),
        ),
        (
            egui::ResizeDirection::East,
            egui::Rect::from_min_max(
                rect.right_top() + egui::vec2(-edge, corner),
                rect.right_bottom() + egui::vec2(0.0, -corner),
            ),
        ),
        (
            egui::ResizeDirection::NorthWest,
            egui::Rect::from_min_size(rect.left_top(), egui::vec2(corner, corner)),
        ),
        (
            egui::ResizeDirection::NorthEast,
            egui::Rect::from_min_size(
                rect.right_top() + egui::vec2(-corner, 0.0),
                egui::vec2(corner, corner),
            ),
        ),
        (
            egui::ResizeDirection::SouthWest,
            egui::Rect::from_min_size(
                rect.left_bottom() + egui::vec2(0.0, -corner),
                egui::vec2(corner, corner),
            ),
        ),
        (
            egui::ResizeDirection::SouthEast,
            egui::Rect::from_min_size(
                rect.right_bottom() - egui::vec2(corner, corner),
                egui::vec2(corner, corner),
            ),
        ),
    ];
    for (index, (direction, rect)) in handles.into_iter().enumerate() {
        let response = ui.interact(
            rect,
            Id::unique(("frame-monitor-resize", index)),
            Sense::drag(),
        );
        if response.drag_started() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
        response.on_hover_cursor(match direction {
            egui::ResizeDirection::North | egui::ResizeDirection::South => {
                egui::CursorIcon::ResizeVertical
            }
            egui::ResizeDirection::West | egui::ResizeDirection::East => {
                egui::CursorIcon::ResizeHorizontal
            }
            egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
                egui::CursorIcon::ResizeNwSe
            }
            egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
                egui::CursorIcon::ResizeNeSw
            }
        });
    }
}

fn snap_state_for_target(target: SnapTarget) -> Option<SnapState> {
    match target {
        SnapTarget::Floating => None,
        SnapTarget::Left => Some(SnapState::Left),
        SnapTarget::Right => Some(SnapState::Right),
        SnapTarget::Top => Some(SnapState::Top),
        SnapTarget::Bottom => Some(SnapState::Bottom),
        SnapTarget::TopLeft => Some(SnapState::TopLeft),
        SnapTarget::TopRight => Some(SnapState::TopRight),
        SnapTarget::BottomLeft => Some(SnapState::BottomLeft),
        SnapTarget::BottomRight => Some(SnapState::BottomRight),
    }
}

fn update_panel_drag(
    state: &mut AppState,
    id: PanelId,
    dragged_rect: PanelRect,
    target: SnapTarget,
    commit_snap: bool,
    workspace: PanelRect,
) {
    let snap = snap_state_for_target(target);
    if commit_snap && let Some(snap) = snap {
        let snapped_rect = apply_snap(dragged_rect, snap, workspace);
        state.apply(canscope_app_core::Command::SetPanelSnap {
            id,
            snap,
            pre_max: None,
            pre_snap: Some(dragged_rect),
        });
        state.apply(canscope_app_core::Command::SetPanelRect {
            id,
            rect: snapped_rect,
        });
    } else {
        let has_snap_state = state.panel_mut(id).is_some_and(|panel| {
            panel.snap != SnapState::Floating || panel.pre_max.is_some() || panel.pre_snap.is_some()
        });
        if has_snap_state {
            state.apply(canscope_app_core::Command::SetPanelSnap {
                id,
                snap: SnapState::Floating,
                pre_max: None,
                pre_snap: None,
            });
        }
        state.apply(canscope_app_core::Command::SetPanelRect {
            id,
            rect: dragged_rect,
        });
    }
}

fn restore_snapped_panel_for_drag(
    state: &mut AppState,
    id: PanelId,
    pointer: Pos2,
    workspace: PanelRect,
) -> bool {
    let Some((snap, pre_snap)) = state
        .panel_mut(id)
        .map(|panel| (panel.snap, panel.pre_snap))
    else {
        return false;
    };
    if matches!(snap, SnapState::Floating | SnapState::Maximized) {
        return false;
    }
    let Some(pre_snap) = pre_snap else {
        return false;
    };

    let restored_rect = drag_to(
        PanelRect::new(
            pointer.x - pre_snap.width * 0.4,
            pointer.y - 15.0,
            pre_snap.width,
            pre_snap.height,
        ),
        DragDelta { x: 0.0, y: 0.0 },
        workspace,
    );
    state.apply(canscope_app_core::Command::SetPanelRect {
        id,
        rect: restored_rect,
    });
    state.apply(canscope_app_core::Command::SetPanelSnap {
        id,
        snap: SnapState::Floating,
        pre_max: None,
        pre_snap: None,
    });
    true
}

fn toggle_maximized(state: &mut AppState, id: canscope_app_core::PanelId, workspace: PanelRect) {
    let Some(panel) = state.panel_mut(id) else {
        return;
    };
    if panel.snap == canscope_app_core::SnapState::Maximized {
        if let Some(pre_max) = panel.pre_max {
            state.apply(canscope_app_core::Command::SetPanelRect {
                id,
                rect: restore_from_max(pre_max),
            });
            state.apply(canscope_app_core::Command::SetPanelSnap {
                id,
                snap: canscope_app_core::SnapState::Floating,
                pre_max: None,
                pre_snap: None,
            });
        }
    } else {
        let pre_max = panel.rect;
        let maximized_rect =
            apply_snap(pre_max, canscope_app_core::SnapState::Maximized, workspace);
        state.apply(canscope_app_core::Command::SetPanelRect {
            id,
            rect: maximized_rect,
        });
        state.apply(canscope_app_core::Command::SetPanelSnap {
            id,
            snap: canscope_app_core::SnapState::Maximized,
            pre_max: Some(pre_max),
            pre_snap: None,
        });
    }
}

fn render_resize_handle(
    ui: &mut Ui,
    state: &mut AppState,
    id: canscope_app_core::PanelId,
    rect: egui::Rect,
    workspace: PanelRect,
    min_size: canscope_app_core::PanelSize,
) {
    let corner_hit_size = 12.0;
    let edge_hit_size = 10.0;
    let handle_rect = egui::Rect::from_center_size(
        rect.right_bottom(),
        egui::vec2(corner_hit_size, corner_hit_size),
    );
    let handles = [
        (
            ResizeDirection::North,
            egui::Rect::from_min_max(
                Pos2::new(
                    rect.min.x + corner_hit_size / 2.0,
                    rect.min.y - edge_hit_size / 2.0,
                ),
                Pos2::new(
                    rect.max.x - corner_hit_size / 2.0,
                    rect.min.y + edge_hit_size / 2.0,
                ),
            ),
        ),
        (
            ResizeDirection::South,
            egui::Rect::from_min_max(
                Pos2::new(
                    rect.min.x + corner_hit_size / 2.0,
                    rect.max.y - edge_hit_size / 2.0,
                ),
                Pos2::new(
                    rect.max.x - corner_hit_size / 2.0,
                    rect.max.y + edge_hit_size / 2.0,
                ),
            ),
        ),
        (
            ResizeDirection::West,
            egui::Rect::from_min_max(
                Pos2::new(
                    rect.min.x - edge_hit_size / 2.0,
                    rect.min.y + corner_hit_size / 2.0,
                ),
                Pos2::new(
                    rect.min.x + edge_hit_size / 2.0,
                    rect.max.y - corner_hit_size / 2.0,
                ),
            ),
        ),
        (
            ResizeDirection::East,
            egui::Rect::from_min_max(
                Pos2::new(
                    rect.max.x - edge_hit_size / 2.0,
                    rect.min.y + corner_hit_size / 2.0,
                ),
                Pos2::new(
                    rect.max.x + edge_hit_size / 2.0,
                    rect.max.y - corner_hit_size / 2.0,
                ),
            ),
        ),
        (
            ResizeDirection::NorthWest,
            egui::Rect::from_center_size(
                rect.left_top(),
                egui::vec2(corner_hit_size, corner_hit_size),
            ),
        ),
        (
            ResizeDirection::NorthEast,
            egui::Rect::from_center_size(
                rect.right_top(),
                egui::vec2(corner_hit_size, corner_hit_size),
            ),
        ),
        (
            ResizeDirection::SouthWest,
            egui::Rect::from_center_size(
                rect.left_bottom(),
                egui::vec2(corner_hit_size, corner_hit_size),
            ),
        ),
        (ResizeDirection::SouthEast, handle_rect),
    ];
    for (direction, handle) in handles {
        let response = ui
            .interact(
                handle,
                Id::unique(("resize", id.0, direction as u8)),
                Sense::drag(),
            )
            .on_hover_cursor(resize_cursor(direction));
        if response.dragged() {
            if let Some(panel) = state.panel_mut(id) {
                let resized_rect = resize(
                    panel.rect,
                    direction,
                    DragDelta {
                        x: response.drag_delta().x,
                        y: response.drag_delta().y,
                    },
                    min_size,
                    workspace,
                );
                state.apply(canscope_app_core::Command::SetPanelRect {
                    id,
                    rect: resized_rect,
                });
            }
        }
    }
}

fn resize_cursor(direction: ResizeDirection) -> egui::CursorIcon {
    match direction {
        ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
        ResizeDirection::West | ResizeDirection::East => egui::CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

fn app_rect_to_egui(rect: PanelRect) -> egui::Rect {
    egui::Rect::from_min_size(
        Pos2::new(rect.x, rect.y),
        egui::vec2(rect.width, rect.height),
    )
}

fn set_panel_clip(ui: &mut Ui, panel: egui::Rect, workspace: PanelRect) {
    ui.set_clip_rect(panel.intersect(app_rect_to_egui(workspace)));
}

fn paint_workspace_background(root: &Ui, workspace: PanelRect, palette: &crate::theme::Palette) {
    root.painter()
        .rect_filled(app_rect_to_egui(workspace), 0.0, palette.bg_primary);
}

fn panel_area_id(id: PanelId) -> Id {
    Id::unique(("panel", id.0))
}

fn render_minimized_panel_taskbar(root: &mut Ui, state: &mut AppState) {
    let mut minimized_panels = state
        .panels
        .iter()
        .filter(|panel| panel.visible && panel.minimized)
        .cloned()
        .collect::<Vec<_>>();
    if minimized_panels.is_empty() {
        return;
    }
    minimized_panels.sort_by_key(|panel| panel.z);

    let palette = crate::theme::palette(root.ctx());
    egui::Panel::bottom("minimized-panel-taskbar")
        .exact_size(28.0)
        .frame(
            egui::Frame::new()
                .fill(palette.bg_secondary)
                .stroke(egui::Stroke::NONE)
                .inner_margin(egui::Margin::ZERO),
        )
        .show_separator_line(false)
        .show(root, |ui| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, palette.bg_secondary);
            ui.painter().line_segment(
                [rect.left_top(), rect.right_top()],
                egui::Stroke::new(1.0, palette.border),
            );
            egui::ScrollArea::horizontal()
                .id_salt("minimized-panel-taskbar-scroll")
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add_space(4.0);
                        for panel in minimized_panels {
                            let response = minimized_panel_button(
                                ui,
                                egui::vec2(132.0, 22.0),
                                &panel.title,
                                panel.kind,
                            );
                            if response.clicked() {
                                state.apply(canscope_app_core::Command::SetPanelMinimized {
                                    id: panel.id,
                                    minimized: false,
                                });
                                state.apply(canscope_app_core::Command::FocusPanel(panel.id));
                            }
                            ui.add_space(2.0);
                        }
                    });
                });
        });
}

fn panel_icon(kind: PanelKind) -> Lucide {
    match kind {
        PanelKind::Chart => Lucide::ChartNoAxesCombined,
        PanelKind::FrameMonitor => Lucide::TableProperties,
        PanelKind::Playback => Lucide::FilePlay,
        PanelKind::Resource => Lucide::FolderTree,
        PanelKind::Placeholder => Lucide::PanelsTopLeft,
    }
}

fn minimized_panel_button(
    ui: &mut Ui,
    size: egui::Vec2,
    title: &str,
    kind: PanelKind,
) -> egui::Response {
    let palette = crate::theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        palette.bg_primary
    } else if response.hovered() {
        palette.bg_tertiary
    } else {
        palette.bg_secondary
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(3), fill);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(3),
        egui::Stroke::new(
            if response.hovered() { 1.5 } else { 1.0 },
            if response.hovered() {
                palette.accent
            } else {
                palette.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            egui::CornerRadius::same(3),
            egui::Stroke::new(2.0, palette.focus_ring),
            egui::StrokeKind::Inside,
        );
    }
    let icon_size = 14.0;
    let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    icon_ui.put(
        egui::Rect::from_center_size(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            egui::Vec2::splat(icon_size),
        ),
        components::icon_with_color(panel_icon(kind), icon_size, palette.text_secondary),
    );
    ui.painter().text(
        egui::pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        sans_font(11.0, 500),
        palette.text_primary,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("恢复面板：{title}"))
    });
    response.on_hover_text(format!("恢复面板：{title}"))
}

fn raise_panel_layer(ctx: &egui::Context, id: PanelId) {
    ctx.move_to_top(LayerId::new(Order::Middle, panel_area_id(id)));
}

fn panel_at_pointer(ctx: &egui::Context, state: &AppState, pos: Pos2) -> Option<PanelId> {
    let layer_id = ctx.layer_id_at(pos)?;
    if layer_id.order != Order::Middle {
        return None;
    }
    state
        .panels
        .iter()
        .find(|panel| panel.visible && !panel.minimized && panel_area_id(panel.id) == layer_id.id)
        .map(|panel| panel.id)
}

fn workspace_rect(root: &Ui) -> PanelRect {
    let available = root.available_rect_before_wrap();
    PanelRect::new(
        available.min.x,
        available.min.y,
        available.width(),
        available.height(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use std::cell::{Cell, RefCell};

    #[test]
    fn frame_monitor_detach_control_is_accessible_and_clickable() {
        let clicked = Cell::new(false);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            clicked.set(
                clicked.get()
                    || panel_titlebar_action(
                        ui,
                        egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(22.0, 22.0)),
                        Id::unique("frame-monitor-detach-test"),
                        Lucide::PanelTopClose,
                        "弹出为独立窗口",
                    )
                    .clicked(),
            );
        });

        harness.get_by_label("弹出为独立窗口").click();
        harness.run();

        assert!(clicked.get());
    }

    #[test]
    fn minimized_panel_button_uses_custom_style_and_restores_accessibly() {
        let clicked = Cell::new(false);
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            clicked.set(
                clicked.get()
                    || minimized_panel_button(
                        ui,
                        egui::vec2(132.0, 28.0),
                        "图形曲线",
                        PanelKind::Chart,
                    )
                    .clicked(),
            );
        });

        harness.get_by_label("恢复面板：图形曲线").click();
        harness.run();

        assert!(clicked.get());
    }

    #[test]
    fn minimized_panel_taskbar_reserves_workspace_height_and_restores_panel() {
        let mut initial_state = AppState::default();
        initial_state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        initial_state.apply(canscope_app_core::Command::OpenPanel(
            PanelKind::FrameMonitor,
        ));
        let panel_ids = initial_state
            .panels
            .iter()
            .map(|panel| panel.id)
            .collect::<Vec<_>>();
        for panel_id in panel_ids {
            initial_state.apply(canscope_app_core::Command::SetPanelMinimized {
                id: panel_id,
                minimized: true,
            });
        }
        let state = RefCell::new(initial_state);
        let available_height = Cell::new(0.0);
        let full_height = Cell::new(0.0);
        let full_rect = Cell::new(egui::Rect::NOTHING);
        let mut harness = Harness::builder()
            .with_size([640.0, 400.0])
            .allow_missing_glyphs()
            .build_ui(|ui| {
                full_height.set(ui.available_height());
                full_rect.set(ui.available_rect_before_wrap());
                render_minimized_panel_taskbar(ui, &mut state.borrow_mut());
                available_height.set(workspace_rect(ui).height);
            });

        let minimized_workspace_height = available_height.get();
        assert!(minimized_workspace_height < full_height.get());
        let chart_button = harness.get_by_label("恢复面板：图形曲线");
        let frame_button = harness.get_by_label("恢复面板：报文");
        let expected_taskbar_center_y = full_rect.get().bottom() - 14.0;
        assert!(
            (chart_button.rect().center().y - expected_taskbar_center_y).abs() < 1.0,
            "taskbar buttons must be vertically centered: button {:?}, taskbar {:?}",
            chart_button.rect(),
            full_rect.get()
        );
        assert!(
            !chart_button.rect().intersects(frame_button.rect()),
            "minimized panel buttons must not overlap: {:?} vs {:?}",
            chart_button.rect(),
            frame_button.rect()
        );
        chart_button.click();
        harness.run();

        assert!(
            state
                .borrow()
                .panels
                .iter()
                .find(|panel| panel.kind == PanelKind::Chart)
                .is_some_and(|panel| !panel.minimized)
        );
        assert!(harness.query_by_label("恢复面板：图形曲线").is_none());
        assert!(harness.query_by_label("恢复面板：报文").is_some());

        harness.get_by_label("恢复面板：报文").click();
        harness.run();
        assert!(state.borrow().panels.iter().all(|panel| !panel.minimized));
        assert!(harness.query_by_label("恢复面板：报文").is_none());
        assert!((available_height.get() - full_height.get()).abs() < 1.0);
        assert!(
            (full_height.get() - minimized_workspace_height - 28.0).abs() < 1.0,
            "taskbar should reserve exactly 28 points"
        );
    }

    #[test]
    fn panel_area_layers_follow_z_order() {
        let context = egui::Context::default();
        let lower_panel = PanelId(1);
        let upper_panel = PanelId(2);
        let render_panels = |panels: &[PanelId], raise: Option<PanelId>| {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                if let Some(id) = raise {
                    raise_panel_layer(ui.ctx(), id);
                }
                for id in panels {
                    Area::new(panel_area_id(*id))
                        .fixed_pos(Pos2::ZERO)
                        .show(ui.ctx(), |ui| {
                            ui.allocate_exact_size(egui::vec2(100.0, 100.0), Sense::hover());
                        });
                }
            });
            output.textures_delta.clear();
        };

        render_panels(&[lower_panel, upper_panel], None);
        render_panels(&[upper_panel, lower_panel], Some(lower_panel));

        assert_eq!(
            context.layer_id_at(Pos2::new(10.0, 10.0)),
            Some(LayerId::new(Order::Middle, panel_area_id(lower_panel)))
        );
    }

    #[test]
    fn clicking_an_exposed_panel_area_focuses_it() {
        let context = egui::Context::default();
        let mut state = AppState::default();
        state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        state.apply(canscope_app_core::Command::OpenPanel(
            PanelKind::FrameMonitor,
        ));
        let chart_id = state
            .panels
            .iter()
            .find(|panel| panel.kind == PanelKind::Chart)
            .unwrap()
            .id;
        let monitor_id = state
            .panels
            .iter()
            .find(|panel| panel.kind == PanelKind::FrameMonitor)
            .unwrap()
            .id;

        let render_panels = |ui: &mut Ui| {
            for (id, rect) in [
                (
                    chart_id,
                    egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(100.0, 100.0)),
                ),
                (
                    monitor_id,
                    egui::Rect::from_min_size(Pos2::new(40.0, 40.0), egui::vec2(40.0, 40.0)),
                ),
            ] {
                Area::new(panel_area_id(id))
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        ui.allocate_exact_size(rect.size(), Sense::hover());
                    });
            }
        };
        let screen_rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(200.0, 200.0));
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            render_panels,
        );
        output.textures_delta.clear();

        let clicked_pos = Pos2::new(10.0, 10.0);
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            render_panels,
        );
        output.textures_delta.clear();
        assert_eq!(
            context.layer_id_at(clicked_pos),
            Some(LayerId::new(Order::Middle, panel_area_id(chart_id)))
        );
        let mut focused_panel = None;
        let input = egui::RawInput {
            screen_rect: Some(screen_rect),
            events: vec![
                egui::Event::PointerMoved(clicked_pos),
                egui::Event::PointerButton {
                    pos: clicked_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            focused_panel = panel_at_pointer(ui.ctx(), &state, clicked_pos);
            render_panels(ui);
        });
        output.textures_delta.clear();

        assert_eq!(focused_panel, Some(chart_id));
        state.apply(canscope_app_core::Command::FocusPanel(chart_id));
        assert!(
            state.panel_mut(chart_id).unwrap().z > state.panel_mut(monitor_id).unwrap().z,
            "Clicking an exposed area of the chart should bring it above the frame monitor"
        );
    }

    #[test]
    fn panel_drag_only_commits_snap_on_release() {
        let workspace = PanelRect::new(0.0, 0.0, 1000.0, 700.0);
        let mut state = AppState {
            workspace,
            ..AppState::default()
        };
        state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        let panel_id = state.panels[0].id;
        let dragged_rect = PanelRect::new(200.0, 160.0, 400.0, 300.0);

        update_panel_drag(
            &mut state,
            panel_id,
            dragged_rect,
            SnapTarget::BottomRight,
            false,
            workspace,
        );
        let panel = state.panel_mut(panel_id).unwrap();
        assert_eq!(panel.snap, SnapState::Floating);
        assert_eq!(panel.rect, dragged_rect);
        assert_eq!(panel.pre_snap, None);

        update_panel_drag(
            &mut state,
            panel_id,
            dragged_rect,
            SnapTarget::BottomRight,
            true,
            workspace,
        );
        let panel = state.panel_mut(panel_id).unwrap();
        assert_eq!(panel.snap, SnapState::BottomRight);
        assert_eq!(panel.rect, PanelRect::new(500.0, 350.0, 500.0, 350.0));
        assert_eq!(panel.pre_snap, Some(dragged_rect));

        let cancelled_rect = PanelRect::new(220.0, 180.0, 400.0, 300.0);
        update_panel_drag(
            &mut state,
            panel_id,
            cancelled_rect,
            SnapTarget::Floating,
            true,
            workspace,
        );
        let panel = state.panel_mut(panel_id).unwrap();
        assert_eq!(panel.snap, SnapState::Floating);
        assert_eq!(panel.rect, cancelled_rect);
        assert_eq!(panel.pre_snap, None);
    }

    #[test]
    fn releasing_outside_each_workspace_edge_commits_snap() {
        let workspace = PanelRect::new(0.0, 0.0, 1000.0, 700.0);
        let cases = [
            (SnapState::Left, -1.0, 300.0),
            (SnapState::Right, 1001.0, 300.0),
            (SnapState::Top, 500.0, -1.0),
            (SnapState::Bottom, 500.0, 701.0),
            (SnapState::TopLeft, -1.0, -1.0),
            (SnapState::TopRight, 1001.0, -1.0),
            (SnapState::BottomLeft, -1.0, 701.0),
            (SnapState::BottomRight, 1001.0, 701.0),
        ];

        for (expected_snap, pointer_x, pointer_y) in cases {
            let mut state = AppState {
                workspace,
                ..AppState::default()
            };
            state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
            let panel_id = state.panels[0].id;
            let dragged_rect = PanelRect::new(200.0, 160.0, 400.0, 300.0);
            let target = geometry::snap_zone(pointer_x, pointer_y, workspace);

            update_panel_drag(&mut state, panel_id, dragged_rect, target, true, workspace);

            let panel = state.panel_mut(panel_id).unwrap();
            assert_eq!(panel.snap, expected_snap);
            assert_eq!(
                panel.rect,
                apply_snap(dragged_rect, expected_snap, workspace)
            );
            assert_eq!(panel.pre_snap, Some(dragged_rect));
        }
    }

    #[test]
    fn dragging_a_snapped_panel_restores_its_floating_rect() {
        let workspace = PanelRect::new(0.0, 0.0, 1000.0, 700.0);
        let mut state = AppState {
            workspace,
            ..AppState::default()
        };
        state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        let panel_id = state.panels[0].id;
        let pre_snap = PanelRect::new(100.0, 100.0, 400.0, 300.0);
        state.apply(canscope_app_core::Command::SetPanelSnap {
            id: panel_id,
            snap: SnapState::TopLeft,
            pre_max: None,
            pre_snap: Some(pre_snap),
        });
        state.apply(canscope_app_core::Command::SetPanelRect {
            id: panel_id,
            rect: apply_snap(pre_snap, SnapState::TopLeft, workspace),
        });

        assert!(restore_snapped_panel_for_drag(
            &mut state,
            panel_id,
            Pos2::new(400.0, 200.0),
            workspace,
        ));

        let panel = state.panel_mut(panel_id).unwrap();
        assert_eq!(panel.snap, SnapState::Floating);
        assert_eq!(panel.pre_snap, None);
        assert_eq!(panel.rect, PanelRect::new(240.0, 185.0, 400.0, 300.0));
    }

    #[test]
    fn workspace_rect_excludes_reserved_top_and_bottom_panels() {
        let mut harness = Harness::builder().with_size([800.0, 600.0]).build_ui(|ui| {
            let bounds = ui.max_rect();
            egui::Panel::top("test-ribbon")
                .exact_size(64.0)
                .show(ui, |_| {});
            egui::Panel::bottom("test-statusbar")
                .exact_size(24.0)
                .show(ui, |_| {});

            let workspace = workspace_rect(ui);
            assert_eq!(workspace.y, bounds.top() + 64.0);
            assert_eq!(workspace.height, bounds.height() - 88.0);
        });
        harness.run();
    }

    #[test]
    fn workspace_background_uses_current_theme_palette() {
        let context = egui::Context::default();
        crate::theme::apply_theme(&context, canscope_app_core::ThemePreference::Light);
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let rect = ui.max_rect();
            paint_workspace_background(
                ui,
                PanelRect::new(rect.left(), rect.top(), rect.width(), rect.height()),
                crate::theme::palette(&context),
            );
        });
        output.textures_delta.clear();

        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Rect(rect)
                if rect.fill == crate::theme::palette(&context).bg_primary
        )));
    }

    #[test]
    fn panel_drawing_is_clipped_to_its_bounds_and_workspace() {
        let context = egui::Context::default();
        let workspace = PanelRect::new(0.0, 0.0, 800.0, 600.0);
        let panel = egui::Rect::from_min_size(egui::pos2(700.0, 500.0), egui::vec2(300.0, 200.0));
        let oversized_draw = egui::Rect::from_min_size(panel.min, egui::vec2(500.0, 300.0));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let fill = crate::theme::palette(ui.ctx()).accent;
            set_panel_clip(ui, panel, workspace);
            ui.painter().rect_filled(oversized_draw, 0.0, fill);
        });
        output.textures_delta.clear();

        let expected_fill = crate::theme::palette(&context).accent;
        let draw_clip = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.fill == expected_fill => Some(shape.clip_rect),
            _ => None,
        });
        assert_eq!(
            draw_clip,
            Some(panel.intersect(app_rect_to_egui(workspace)))
        );
    }

    #[test]
    fn maximize_action_restores_the_original_panel_rect() {
        let mut state = AppState::default();
        state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        let panel_id = state.panels[0].id;
        let original_rect = state.panels[0].rect;
        let workspace = PanelRect::new(0.0, 0.0, 1200.0, 800.0);

        toggle_maximized(&mut state, panel_id, workspace);
        assert_eq!(state.panels[0].snap, SnapState::Maximized);
        assert_eq!(state.panels[0].rect, workspace);

        toggle_maximized(&mut state, panel_id, workspace);
        assert_eq!(state.panels[0].snap, SnapState::Floating);
        assert_eq!(state.panels[0].rect, original_rect);
    }

    #[test]
    fn resizing_each_panel_edge_and_corner_uses_the_matching_cursor() {
        let mut state = AppState::default();
        state.apply(canscope_app_core::Command::OpenPanel(PanelKind::Chart));
        let panel_id = state.panels[0].id;
        let panel_rect = PanelRect::new(20.0, 20.0, 280.0, 200.0);
        let workspace = PanelRect::new(0.0, 0.0, 320.0, 240.0);
        let min_size = state.panels[0].min_size;
        let mut harness = Harness::builder().with_size([320.0, 240.0]).build_ui(|ui| {
            render_resize_handle(
                ui,
                &mut state,
                panel_id,
                app_rect_to_egui(panel_rect),
                workspace,
                min_size,
            );
        });
        harness.run();

        let panel = app_rect_to_egui(panel_rect);
        let cases = [
            (
                egui::pos2(panel.left() + 40.0, panel.top() + 1.0),
                egui::CursorIcon::ResizeVertical,
            ),
            (
                egui::pos2(panel.right() - 40.0, panel.bottom() - 1.0),
                egui::CursorIcon::ResizeVertical,
            ),
            (
                egui::pos2(panel.left() + 1.0, panel.top() + 40.0),
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                egui::pos2(panel.right() - 1.0, panel.bottom() - 40.0),
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                panel.left_top() + egui::vec2(1.0, 1.0),
                egui::CursorIcon::ResizeNwSe,
            ),
            (
                panel.right_top() + egui::vec2(-1.0, 1.0),
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                panel.left_bottom() + egui::vec2(1.0, -1.0),
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                panel.right_bottom() + egui::vec2(-1.0, -1.0),
                egui::CursorIcon::ResizeNwSe,
            ),
        ];
        for (position, expected_cursor) in cases {
            harness.hover_at(position);
            harness.run();
            assert_eq!(
                harness.output().platform_output.cursor_icon,
                expected_cursor
            );
        }
    }
}
