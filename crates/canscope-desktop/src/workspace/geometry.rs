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

pub fn drag_to(rect: PanelRect, delta: DragDelta, workspace: PanelRect) -> PanelRect {
    let mut x = rect.x + delta.x;
    let mut y = rect.y + delta.y;
    x = x.clamp(workspace.x, workspace.x + workspace.width - rect.width);
    y = y.clamp(workspace.y, workspace.y + workspace.height - rect.height);
    PanelRect::new(x, y, rect.width, rect.height)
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

    if matches!(
        direction,
        ResizeDirection::North | ResizeDirection::NorthWest | ResizeDirection::NorthEast
    ) {
        top += delta.y;
    }
    if matches!(
        direction,
        ResizeDirection::South | ResizeDirection::SouthWest | ResizeDirection::SouthEast
    ) {
        bottom += delta.y;
    }
    if matches!(
        direction,
        ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest
    ) {
        left += delta.x;
    }
    if matches!(
        direction,
        ResizeDirection::East | ResizeDirection::NorthEast | ResizeDirection::SouthEast
    ) {
        right += delta.x;
    }

    left = left.max(workspace.x);
    top = top.max(workspace.y);
    right = right.min(workspace.x + workspace.width);
    bottom = bottom.min(workspace.y + workspace.height);

    if right - left < min.width {
        match direction {
            ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest => {
                left = right - min.width;
            }
            _ => right = left + min.width,
        }
    }
    if bottom - top < min.height {
        match direction {
            ResizeDirection::North | ResizeDirection::NorthWest | ResizeDirection::NorthEast => {
                top = bottom - min.height;
            }
            _ => bottom = top + min.height,
        }
    }

    PanelRect::new(left, top, right - left, bottom - top)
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
    fn drag_is_clamped_to_workspace() {
        let rect = PanelRect::new(800.0, 500.0, 200.0, 200.0);
        let dragged = drag_to(rect, DragDelta { x: 500.0, y: 500.0 }, workspace());
        assert_eq!(dragged.x, 800.0);
        assert_eq!(dragged.y, 500.0);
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
