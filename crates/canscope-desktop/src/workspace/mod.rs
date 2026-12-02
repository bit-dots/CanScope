pub mod geometry;

use canscope_app_core::{AppState, PanelKind, PanelRect};
use egui::{Align2, Area, Color32, Id, Pos2, Sense, Ui};

use geometry::{
    DragDelta, ResizeDirection, SnapTarget, apply_snap, drag_to, resize, restore_from_max,
    snap_zone,
};

pub fn render(root: &mut Ui, state: &mut AppState) {
    let central = root.available_rect_before_wrap();
    let workspace_rect = PanelRect::new(
        central.min.x,
        central.min.y,
        central.width(),
        central.height(),
    );
    state.workspace = workspace_rect;

    let mut z_ordered: Vec<_> = state.panels.clone();
    z_ordered.sort_by_key(|panel| panel.z);

    for (index, panel) in z_ordered.into_iter().enumerate() {
        if !panel.visible {
            continue;
        }
        if panel.minimized {
            let strip_rect = egui::Rect::from_min_size(
                Pos2::new(
                    workspace_rect.x + index as f32 * 140.0,
                    workspace_rect.y + workspace_rect.height - 28.0,
                ),
                egui::vec2(132.0, 28.0),
            );
            Area::new(Id::unique(("minimized", panel.id.0)))
                .fixed_pos(strip_rect.min)
                .show(root, |ui| {
                    let response = ui.add_sized(strip_rect.size(), egui::Button::new(&panel.title));
                    if response.clicked() {
                        state.apply(canscope_app_core::Command::SetPanelMinimized {
                            id: panel.id,
                            minimized: false,
                        });
                        state.apply(canscope_app_core::Command::FocusPanel(panel.id));
                    }
                });
            continue;
        }

        let rect = app_rect_to_egui(panel.rect);
        let title = panel.title.clone();
        let panel_id = panel.id;
        let min_size = panel.min_size;

        Area::new(Id::unique(("panel", panel_id.0)))
            .fixed_pos(rect.min)
            .constrain(false)
            .show(root, |ui| {
                ui.allocate_ui(rect.size(), |ui| {
                    let frame = egui::Frame::new()
                        .fill(Color32::from_rgb(32, 35, 36))
                        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(57, 62, 63)))
                        .corner_radius(4.0)
                        .inner_margin(8.0);
                    frame.show(ui, |ui| {
                        ui.set_min_size(rect.size());
                        let title_bar = ui.allocate_rect(
                            egui::Rect::from_min_size(
                                ui.cursor().min,
                                egui::vec2(rect.width(), 32.0),
                            ),
                            Sense::click_and_drag(),
                        );
                        ui.painter().rect_filled(
                            title_bar.rect,
                            4.0,
                            Color32::from_rgb(40, 44, 45),
                        );
                        ui.painter().text(
                            title_bar.rect.left_center() + egui::vec2(8.0, 0.0),
                            Align2::LEFT_CENTER,
                            title,
                            egui::FontId::proportional(13.0),
                            Color32::from_rgb(226, 229, 227),
                        );

                        let close_id = Id::unique(("close", panel_id.0));
                        let close_rect = egui::Rect::from_center_size(
                            title_bar.rect.right_center() - egui::vec2(18.0, 0.0),
                            egui::vec2(22.0, 22.0),
                        );
                        let close_response = ui.interact(close_rect, close_id, Sense::click());
                        ui.painter().text(
                            close_rect.center(),
                            Align2::CENTER_CENTER,
                            "×",
                            egui::FontId::proportional(16.0),
                            Color32::from_rgb(226, 229, 227),
                        );
                        if close_response.clicked() {
                            state.apply(canscope_app_core::Command::ClosePanel(panel_id));
                        }

                        let minimize_id = Id::unique(("minimize", panel_id.0));
                        let minimize_rect = egui::Rect::from_center_size(
                            title_bar.rect.right_center() - egui::vec2(42.0, 0.0),
                            egui::vec2(22.0, 22.0),
                        );
                        let minimize_response =
                            ui.interact(minimize_rect, minimize_id, Sense::click());
                        ui.painter().text(
                            minimize_rect.center(),
                            Align2::CENTER_CENTER,
                            "—",
                            egui::FontId::proportional(13.0),
                            Color32::from_rgb(226, 229, 227),
                        );
                        if minimize_response.clicked() {
                            state.apply(canscope_app_core::Command::SetPanelMinimized {
                                id: panel_id,
                                minimized: true,
                            });
                        }

                        if title_bar.clicked() {
                            state.apply(canscope_app_core::Command::FocusPanel(panel_id));
                        }
                        if title_bar.dragged() {
                            let delta = title_bar.drag_delta();
                            if let Some(target) = state.panel_mut(panel_id) {
                                target.rect = drag_to(
                                    target.rect,
                                    DragDelta {
                                        x: delta.x,
                                        y: delta.y,
                                    },
                                    workspace_rect,
                                );
                                target.snap = canscope_app_core::SnapState::Floating;
                                if let Some(pointer) = ui.ctx().pointer_hover_pos() {
                                    target.snap =
                                        match snap_zone(pointer.x, pointer.y, workspace_rect) {
                                            SnapTarget::Left => canscope_app_core::SnapState::Left,
                                            SnapTarget::Right => {
                                                canscope_app_core::SnapState::Right
                                            }
                                            SnapTarget::Top => canscope_app_core::SnapState::Top,
                                            SnapTarget::Bottom => {
                                                canscope_app_core::SnapState::Bottom
                                            }
                                            SnapTarget::Floating => {
                                                canscope_app_core::SnapState::Floating
                                            }
                                        };
                                    if target.snap != canscope_app_core::SnapState::Floating {
                                        target.rect =
                                            apply_snap(target.rect, target.snap, workspace_rect);
                                    }
                                }
                            }
                        }
                        if title_bar.double_clicked() {
                            toggle_maximized(state, panel_id, workspace_rect);
                        }

                        let content_rect = ui.available_rect_before_wrap();
                        if panel_kind(state, panel_id) == PanelKind::Chart {
                            ui.label("图表面板占位（N2c 渲染）");
                        } else {
                            ui.label("占位面板");
                        }
                        let _ = content_rect;

                        render_resize_handle(ui, state, panel_id, rect, workspace_rect, min_size);
                    });
                });
            });
    }
}

fn panel_kind(state: &AppState, id: canscope_app_core::PanelId) -> PanelKind {
    state
        .panels
        .iter()
        .find(|panel| panel.id == id)
        .map(|panel| panel.kind)
        .unwrap_or(PanelKind::Placeholder)
}

fn toggle_maximized(state: &mut AppState, id: canscope_app_core::PanelId, workspace: PanelRect) {
    let Some(panel) = state.panel_mut(id) else {
        return;
    };
    if panel.snap == canscope_app_core::SnapState::Maximized {
        if let Some(pre_max) = panel.pre_max {
            panel.rect = restore_from_max(pre_max);
        }
        panel.snap = canscope_app_core::SnapState::Floating;
        panel.pre_max = None;
    } else {
        panel.pre_max = Some(panel.rect);
        panel.rect = apply_snap(
            panel.rect,
            canscope_app_core::SnapState::Maximized,
            workspace,
        );
        panel.snap = canscope_app_core::SnapState::Maximized;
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
    let handle_rect = egui::Rect::from_center_size(rect.right_bottom(), egui::vec2(14.0, 14.0));
    let handles = [
        (
            ResizeDirection::North,
            egui::Rect::from_min_size(
                Pos2::new(rect.center().x - 4.0, rect.min.y - 5.0),
                egui::vec2(8.0, 10.0),
            ),
        ),
        (
            ResizeDirection::South,
            egui::Rect::from_min_size(
                Pos2::new(rect.center().x - 4.0, rect.max.y - 5.0),
                egui::vec2(8.0, 10.0),
            ),
        ),
        (
            ResizeDirection::West,
            egui::Rect::from_min_size(
                Pos2::new(rect.min.x - 5.0, rect.center().y - 4.0),
                egui::vec2(10.0, 8.0),
            ),
        ),
        (
            ResizeDirection::East,
            egui::Rect::from_min_size(
                Pos2::new(rect.max.x - 5.0, rect.center().y - 4.0),
                egui::vec2(10.0, 8.0),
            ),
        ),
        (
            ResizeDirection::NorthWest,
            egui::Rect::from_center_size(rect.left_top(), egui::vec2(12.0, 12.0)),
        ),
        (
            ResizeDirection::NorthEast,
            egui::Rect::from_center_size(rect.right_top(), egui::vec2(12.0, 12.0)),
        ),
        (
            ResizeDirection::SouthWest,
            egui::Rect::from_center_size(rect.left_bottom(), egui::vec2(12.0, 12.0)),
        ),
        (ResizeDirection::SouthEast, handle_rect),
    ];
    for (direction, handle) in handles {
        let response = ui.interact(
            handle,
            Id::unique(("resize", id.0, direction as u8)),
            Sense::drag(),
        );
        if response.dragged() {
            if let Some(panel) = state.panel_mut(id) {
                panel.rect = resize(
                    panel.rect,
                    direction,
                    DragDelta {
                        x: response.drag_delta().x,
                        y: response.drag_delta().y,
                    },
                    min_size,
                    workspace,
                );
            }
        }
    }
}

fn app_rect_to_egui(rect: PanelRect) -> egui::Rect {
    egui::Rect::from_min_size(
        Pos2::new(rect.x, rect.y),
        egui::vec2(rect.width, rect.height),
    )
}
