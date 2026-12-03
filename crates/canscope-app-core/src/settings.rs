use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameColumn {
    #[default]
    Time,
    Channel,
    CanId,
    Name,
    Type,
    Direction,
    Dlc,
    Data,
    Signals,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FrameSettings {
    pub visible_columns: Vec<FrameColumn>,
    pub column_widths: Vec<f32>,
    pub time_format: crate::FrameTimeFormat,
    pub can_id_format: String,
    pub auto_scroll: bool,
    pub monitor_refresh_rate: u8,
    pub highlight_changes: bool,
}

impl Default for FrameSettings {
    fn default() -> Self {
        Self {
            visible_columns: vec![
                FrameColumn::Time,
                FrameColumn::Channel,
                FrameColumn::CanId,
                FrameColumn::Name,
                FrameColumn::Type,
                FrameColumn::Direction,
                FrameColumn::Dlc,
                FrameColumn::Data,
                FrameColumn::Signals,
            ],
            column_widths: vec![132.0, 76.0, 92.0, 132.0, 72.0, 72.0, 48.0, 210.0, 160.0],
            time_format: crate::FrameTimeFormat::default(),
            can_id_format: "0x".into(),
            auto_scroll: true,
            monitor_refresh_rate: 10,
            highlight_changes: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CacheSettings {
    pub memory_limit_mb: Option<u32>,
    pub full_policy: String,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            memory_limit_mb: None,
            full_policy: "evict-oldest".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogSettings {
    pub max_rows: usize,
    pub time_format: String,
    pub levels: Vec<String>,
    pub write_file: bool,
    pub file_path: Option<String>,
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            max_rows: 10_000,
            time_format: "relative".into(),
            levels: vec!["error".into(), "warn".into(), "info".into()],
            write_file: false,
            file_path: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub frame: FrameSettings,
    pub chart: crate::ChartViewJson,
    pub cache: CacheSettings,
    pub log: LogSettings,
    pub restore_last_project_on_startup: bool,
}

impl AppSettings {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_settings_fields_use_defaults() {
        let settings = AppSettings::from_json("{}").unwrap();
        assert_eq!(settings.frame.monitor_refresh_rate, 10);
        assert_eq!(settings.frame.column_widths.len(), 9);
        assert_eq!(
            settings.frame.time_format,
            crate::FrameTimeFormat::RelativeToStart
        );
        assert!(!settings.restore_last_project_on_startup);
        assert!(settings.chart.grid_enabled);
    }

    #[test]
    fn frame_time_format_deserializes_from_settings() {
        let settings =
            AppSettings::from_json(r#"{"frame":{"timeFormat":"relative-to-prev"}}"#).unwrap();
        assert_eq!(
            settings.frame.time_format,
            crate::FrameTimeFormat::RelativeToPrev
        );
    }

    #[test]
    fn frame_column_settings_round_trip() {
        let mut settings = AppSettings::default();
        settings.frame.visible_columns = vec![FrameColumn::CanId, FrameColumn::Data];
        settings.frame.column_widths[2] = 144.0;
        let json = settings.to_json().unwrap();
        let restored = AppSettings::from_json(&json).unwrap();
        assert_eq!(
            restored.frame.visible_columns,
            settings.frame.visible_columns
        );
        assert_eq!(restored.frame.column_widths[2], 144.0);
    }
}
