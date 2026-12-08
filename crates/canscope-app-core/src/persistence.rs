use serde::{Deserialize, Serialize};

use crate::{ChartWindowState, PanelKind, PanelWindow, UiState};

pub const UI_LAYOUT_VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiLayout {
    pub version: u32,
    pub panels: Vec<PanelWindow>,
    pub sidebar: UiState,
    #[serde(default)]
    pub chart: Option<ChartWindowState>,
}

impl UiLayout {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut layout: Self = serde_json::from_str(json)?;
        if layout.version == 1 {
            layout.version = UI_LAYOUT_VERSION;
            if layout.chart.is_none()
                && layout
                    .panels
                    .iter()
                    .any(|panel| panel.kind == PanelKind::Chart)
            {
                layout.chart = Some(ChartWindowState::default());
            }
        }
        Ok(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PanelId, PanelKind, PanelRect, PanelSize, PanelWindow, SnapState};
    use canscope_chartdata::SeriesKey;

    #[test]
    fn layout_json_round_trip() {
        let layout = UiLayout {
            version: UI_LAYOUT_VERSION,
            panels: vec![
                PanelWindow {
                    id: PanelId(1),
                    kind: PanelKind::Chart,
                    title: "曲线".to_string(),
                    rect: PanelRect::new(0.0, 0.0, 500.0, 350.0),
                    z: 1,
                    visible: true,
                    minimized: false,
                    snap: SnapState::TopLeft,
                    pre_max: None,
                    pre_snap: Some(PanelRect::new(100.0, 80.0, 640.0, 480.0)),
                    min_size: PanelSize {
                        width: 320.0,
                        height: 240.0,
                    },
                },
                PanelWindow {
                    id: PanelId(2),
                    kind: PanelKind::FrameMonitor,
                    title: "报文".to_string(),
                    rect: PanelRect::new(180.0, 120.0, 720.0, 360.0),
                    z: 2,
                    visible: false,
                    minimized: false,
                    snap: SnapState::Floating,
                    pre_max: None,
                    pre_snap: None,
                    min_size: PanelSize {
                        width: 560.0,
                        height: 240.0,
                    },
                },
            ],
            sidebar: UiState {
                sidebar_visible: true,
                sidebar_width: 260.0,
            },
            chart: Some({
                let mut chart = ChartWindowState::default();
                chart.view.y.0.insert(
                    SeriesKey {
                        bus_id: 0,
                        can_id: 1,
                        is_extended: false,
                        signal_name: "test".into(),
                    },
                    (-1.0, 1.0),
                );
                chart
            }),
        };

        let json = layout.to_json().unwrap();
        let decoded = UiLayout::from_json(&json).unwrap();
        assert_eq!(decoded, layout);
    }

    #[test]
    fn version_one_layout_migrates_chart_to_default_view_state() {
        let layout = UiLayout {
            version: 1,
            panels: vec![PanelWindow {
                id: PanelId(1),
                kind: PanelKind::Chart,
                title: "曲线".to_string(),
                rect: PanelRect::new(0.0, 0.0, 640.0, 480.0),
                z: 1,
                visible: true,
                minimized: false,
                snap: SnapState::Floating,
                pre_max: None,
                pre_snap: None,
                min_size: PanelSize {
                    width: 320.0,
                    height: 240.0,
                },
            }],
            sidebar: UiState::default(),
            chart: None,
        };
        let mut value = serde_json::to_value(layout).unwrap();
        value.as_object_mut().unwrap().remove("chart");
        let json = value.to_string();

        let migrated = UiLayout::from_json(&json).unwrap();
        assert_eq!(migrated.version, UI_LAYOUT_VERSION);
        assert_eq!(migrated.chart, Some(ChartWindowState::default()));
    }
}
