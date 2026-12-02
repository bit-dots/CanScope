use serde::{Deserialize, Serialize};

use crate::{PanelWindow, UiState};

pub const UI_LAYOUT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiLayout {
    pub version: u32,
    pub panels: Vec<PanelWindow>,
    pub sidebar: UiState,
}

impl UiLayout {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

pub trait LayoutPersistence {
    fn load_layout(&self) -> Option<UiLayout>;
    fn save_layout(&self, layout: &UiLayout) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PanelId, PanelKind, PanelRect, PanelSize, PanelWindow, SnapState};

    #[test]
    fn layout_json_round_trip() {
        let layout = UiLayout {
            version: UI_LAYOUT_VERSION,
            panels: vec![PanelWindow {
                id: PanelId(1),
                kind: PanelKind::Chart,
                title: "曲线".to_string(),
                rect: PanelRect::new(100.0, 80.0, 640.0, 480.0),
                z: 1,
                visible: true,
                minimized: false,
                snap: SnapState::Floating,
                pre_max: None,
                min_size: PanelSize {
                    width: 320.0,
                    height: 240.0,
                },
            }],
            sidebar: UiState {
                sidebar_visible: true,
                sidebar_width: 260.0,
            },
        };

        let json = layout.to_json().unwrap();
        let decoded = UiLayout::from_json(&json).unwrap();
        assert_eq!(decoded, layout);
    }
}
