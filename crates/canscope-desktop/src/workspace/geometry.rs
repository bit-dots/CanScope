use canscope_app_core::{PanelRect, PanelSize, SnapState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ResizeDirection {
    North,
    South,
    West,
    East,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragDelta {
    pub x: f32,
    pub y: f32,
}

pub const PANEL_TITLE_BAR_HEIGHT: f32 = 32.0;
const MIN_VISIBLE_TITLE_BAR_WIDTH: f32 = 100.0;
const MIN_VISIBLE_TITLE_BAR_HEIGHT: f32 = 20.0;

pub fn constrain_title_bar_visibility(rect: PanelRect, workspace: PanelRect) -> PanelRect {
    let visible_width = MIN_VISIBLE_TITLE_BAR_WIDTH
        .min(rect.width.max(0.0))
        .min(workspace.width.max(0.0));
    let visible_height = MIN_VISIBLE_TITLE_BAR_HEIGHT
        .min(PANEL_TITLE_BAR_HEIGHT)
        .min(rect.height.max(0.0))
        .min(workspace.height.max(0.0));
    let min_x = workspace.x - rect.width + visible_width;
    let max_x = workspace.x + workspace.width - visible_width;
    let min_y = workspace.y - PANEL_TITLE_BAR_HEIGHT + visible_height;
    let max_y = workspace.y + workspace.height - visible_height;

    PanelRect::new(
        rect.x.clamp(min_x, max_x),
        rect.y.clamp(min_y, max_y),
        rect.width,
        rect.height,
    )
}

pub fn drag_to(rect: PanelRect, delta: DragDelta, workspace: PanelRect) -> PanelRect {
    constrain_title_bar_visibility(
        PanelRect::new(rect.x + delta.x, rect.y + delta.y, rect.width, rect.height),
        workspace,
    )
}

pub fn resize(
    rect: PanelRect,
    direction: ResizeDirection,
    delta: DragDelta,
    min: PanelSize,
    workspace: PanelRect,
) -> PanelRect {
    let mut left = rect.x;
    let mut top = rect.y;
    let mut right = rect.x + rect.width;
    let mut bottom = rect.y + rect.height;
    let is_west_resize = matches!(
        direction,
        ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest
    );
    let is_north_resize = matches!(
        direction,
        ResizeDirection::North | ResizeDirection::NorthWest | ResizeDirection::NorthEast
    );

    if is_north_resize {
        top += delta.y;
    }
    if matches!(
        direction,
        ResizeDirection::South | ResizeDirection::SouthWest | ResizeDirection::SouthEast
    ) {
        bottom += delta.y;
    }
    if is_west_resize {
        left += delta.x;
    }
    if matches!(
        direction,
        ResizeDirection::East | ResizeDirection::NorthEast | ResizeDirection::SouthEast
    ) {
        right += delta.x;
    }

    let max_width = workspace.width.max(0.0);
    let max_height = workspace.height.max(0.0);
    let width = (right - left).clamp(min.width.max(0.0).min(max_width), max_width);
    let height = (bottom - top).clamp(min.height.max(0.0).min(max_height), max_height);
    if is_west_resize {
        left = right - width;
    } else {
        right = left + width;
    }
    if is_north_resize {
        top = bottom - height;
    } else {
        bottom = top + height;
    }

    constrain_title_bar_visibility(
        PanelRect::new(left, top, right - left, bottom - top),
        workspace,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapTarget {
    Floating,
    Left,
    Right,
    Top,
    Bottom,
}

pub fn snap_zone(pointer_x: f32, pointer_y: f32, workspace: PanelRect) -> SnapTarget {
    const EDGE: f32 = 24.0;
    if pointer_x <= workspace.x + EDGE {
        SnapTarget::Left
    } else if pointer_x >= workspace.x + workspace.width - EDGE {
        SnapTarget::Right
    } else if pointer_y <= workspace.y + EDGE {
        SnapTarget::Top
    } else if pointer_y >= workspace.y + workspace.height - EDGE {
        SnapTarget::Bottom
    } else {
        SnapTarget::Floating
    }
}

pub fn apply_snap(rect: PanelRect, snap: SnapState, workspace: PanelRect) -> PanelRect {
    match snap {
        SnapState::Maximized => workspace,
        SnapState::Left => PanelRect::new(
            workspace.x,
            workspace.y,
            workspace.width * 0.5,
            workspace.height,
        ),
        SnapState::Right => PanelRect::new(
            workspace.x + workspace.width * 0.5,
            workspace.y,
            workspace.width * 0.5,
            workspace.height,
        ),
        SnapState::Top => PanelRect::new(
            workspace.x,
            workspace.y,
            workspace.width,
            workspace.height * 0.5,
        ),
        SnapState::Bottom => PanelRect::new(
            workspace.x,
            workspace.y + workspace.height * 0.5,
            workspace.width,
            workspace.height * 0.5,
        ),
        SnapState::Floating => rect,
    }
}

pub fn restore_from_max(pre_max: PanelRect) -> PanelRect {
    pre_max
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> PanelRect {
        PanelRect::new(0.0, 0.0, 1000.0, 700.0)
    }

    #[test]
    fn drag_keeps_title_bar_reachable_when_panel_overflows() {
        let rect = PanelRect::new(100.0, 100.0, 400.0, 300.0);
        let workspace_rect = workspace();

        let dragged = drag_to(
            rect,
            DragDelta {
                x: -900.0,
                y: -500.0,
            },
            workspace_rect,
        );
        assert_eq!(dragged.x, -300.0);
        assert_eq!(dragged.y, -12.0);
        assert_eq!(dragged.x + dragged.width, 100.0);
        assert_eq!(dragged.y + PANEL_TITLE_BAR_HEIGHT, 20.0);

        let dragged = drag_to(rect, DragDelta { x: 900.0, y: 900.0 }, workspace_rect);
        assert_eq!(dragged.x, 900.0);
        assert_eq!(dragged.y, 680.0);
        assert_eq!(workspace_rect.x + workspace_rect.width - dragged.x, 100.0);
        assert_eq!(workspace_rect.y + workspace_rect.height - dragged.y, 20.0);
    }

    #[test]
    fn resize_preserves_an_existing_overflow_position() {
        let rect = PanelRect::new(900.0, 100.0, 400.0, 300.0);
        let resized = resize(
            rect,
            ResizeDirection::West,
            DragDelta { x: -100.0, y: 0.0 },
            PanelSize {
                width: 200.0,
                height: 160.0,
            },
            workspace(),
        );
        assert_eq!(resized, PanelRect::new(800.0, 100.0, 500.0, 300.0));
    }

    #[test]
    fn resize_enforces_minimum_size() {
        let rect = PanelRect::new(100.0, 100.0, 400.0, 300.0);
        let resized = resize(
            rect,
            ResizeDirection::SouthEast,
            DragDelta {
                x: -500.0,
                y: -500.0,
            },
            PanelSize {
                width: 320.0,
                height: 240.0,
            },
            workspace(),
        );
        assert!(resized.width >= 320.0);
        assert!(resized.height >= 240.0);
    }

    #[test]
    fn maximize_and_restore_round_trip() {
        let rect = PanelRect::new(100.0, 80.0, 500.0, 400.0);
        let maximized = apply_snap(rect, SnapState::Maximized, workspace());
        assert_eq!(maximized, workspace());
        assert_eq!(restore_from_max(rect), rect);
    }

    #[test]
    fn snap_zone_detects_edges() {
        let workspace = workspace();
        assert_eq!(snap_zone(5.0, 300.0, workspace), SnapTarget::Left);
        assert_eq!(snap_zone(995.0, 300.0, workspace), SnapTarget::Right);
        assert_eq!(snap_zone(500.0, 5.0, workspace), SnapTarget::Top);
        assert_eq!(snap_zone(500.0, 695.0, workspace), SnapTarget::Bottom);
    }
}
