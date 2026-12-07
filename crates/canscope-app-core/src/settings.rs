use serde::{Deserialize, Serialize};

const FRAME_DATA_COLUMN_WIDTH_INDEX: usize = 7;
pub const FRAME_DATA_COLUMN_MAX_WIDTH: f32 = 4096.0;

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
            ],
            column_widths: vec![120.0, 55.0, 50.0, 120.0, 60.0, 44.0, 40.0, 0.0, 160.0],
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    Dark,
    Light,
    #[default]
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub frame: FrameSettings,
    pub chart: crate::ChartViewJson,
    pub cache: CacheSettings,
    pub log: LogSettings,
    pub theme_preference: ThemePreference,
    pub restore_last_project_on_startup: bool,
}

impl AppSettings {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut settings: Self = serde_json::from_str(json)?;
        settings.normalize();
        Ok(settings)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn normalize(&mut self) {
        let defaults = FrameSettings::default();
        self.frame.monitor_refresh_rate = self.frame.monitor_refresh_rate.clamp(1, 30);
        let mut unique_columns = Vec::with_capacity(self.frame.visible_columns.len());
        self.frame.visible_columns.retain(|column| {
            if unique_columns.contains(column) {
                false
            } else {
                unique_columns.push(*column);
                true
            }
        });
        if self.frame.visible_columns.is_empty() {
            self.frame.visible_columns = defaults.visible_columns;
        }
        while self.frame.column_widths.len() < defaults.column_widths.len() {
            let index = self.frame.column_widths.len();
            self.frame.column_widths.push(defaults.column_widths[index]);
        }
        self.frame.column_widths.truncate(9);
        for (index, width) in self.frame.column_widths.iter_mut().enumerate() {
            if !width.is_finite() {
                *width = defaults.column_widths[index];
            }
            let max_width = if index == FRAME_DATA_COLUMN_WIDTH_INDEX {
                FRAME_DATA_COLUMN_MAX_WIDTH
            } else {
                600.0
            };
            *width = width.clamp(32.0, max_width);
        }
        if !matches!(self.frame.can_id_format.as_str(), "0x" | "no-prefix") {
            self.frame.can_id_format = defaults.can_id_format;
        }

        self.cache.memory_limit_mb = self
            .cache
            .memory_limit_mb
            .map(|limit| limit.clamp(16, 65_536));
        if !matches!(
            self.cache.full_policy.as_str(),
            "evict-oldest" | "clear-all" | "stop-measurement"
        ) {
            self.cache.full_policy = CacheSettings::default().full_policy;
        }
        self.log.max_rows = self.log.max_rows.clamp(100, 1_000_000);
        if !matches!(self.log.time_format.as_str(), "relative" | "absolute") {
            self.log.time_format = LogSettings::default().time_format;
        }
        self.log.levels.retain(|level| {
            matches!(
                level.as_str(),
                "error" | "warn" | "info" | "debug" | "trace"
            )
        });
        let mut unique_levels = Vec::with_capacity(self.log.levels.len());
        self.log.levels.retain(|level| {
            if unique_levels.contains(level) {
                false
            } else {
                unique_levels.push(level.clone());
                true
            }
        });
        if !matches!(
            self.chart.time_format.as_str(),
            "relative-seconds" | "relative-days" | "absolute"
        ) {
            self.chart.time_format = crate::ChartViewJson::default().time_format;
        }
        if !matches!(self.chart.view_mode.as_str(), "overlay" | "stacked") {
            self.chart.view_mode = crate::ChartViewJson::default().view_mode;
        }
        if !self.chart.y_axis_viewport_width.is_finite() {
            self.chart.y_axis_viewport_width =
                crate::ChartViewJson::default().y_axis_viewport_width;
        }
        self.chart.y_axis_viewport_width = self.chart.y_axis_viewport_width.clamp(40.0, 160.0);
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
        assert_eq!(settings.theme_preference, ThemePreference::System);
        assert!(!settings.restore_last_project_on_startup);
        assert!(settings.chart.grid_enabled);
    }

    #[test]
    fn theme_preference_round_trips_and_defaults_for_legacy_settings() {
        let legacy = AppSettings::from_json(r#"{"restoreLastProjectOnStartup":true}"#).unwrap();
        assert_eq!(legacy.theme_preference, ThemePreference::System);

        let settings = AppSettings {
            theme_preference: ThemePreference::System,
            ..AppSettings::default()
        };
        let json = settings.to_json().unwrap();
        let restored = AppSettings::from_json(&json).unwrap();
        assert_eq!(restored.theme_preference, ThemePreference::System);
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
        settings.frame.column_widths[7] = 1200.0;
        let json = settings.to_json().unwrap();
        let restored = AppSettings::from_json(&json).unwrap();
        assert_eq!(
            restored.frame.visible_columns,
            settings.frame.visible_columns
        );
        assert_eq!(restored.frame.column_widths[2], 144.0);
        assert_eq!(restored.frame.column_widths[7], 1200.0);
    }

    #[test]
    fn invalid_settings_are_normalized_before_ui_use() {
        let settings = AppSettings::from_json(
            r#"{
                "frame":{"visibleColumns":[],"columnWidths":[12],"monitorRefreshRate":0},
                "cache":{"memoryLimitMb":1,"fullPolicy":"unknown"},
                "log":{"maxRows":1,"timeFormat":"unknown","levels":["verbose"]},
                "chart":{"timeFormat":"unknown","viewMode":"unknown","yAxisViewportWidth":999}
            }"#,
        )
        .unwrap();

        assert_eq!(
            settings.frame.visible_columns,
            FrameSettings::default().visible_columns
        );
        assert_eq!(settings.frame.column_widths.len(), 9);
        assert_eq!(settings.frame.column_widths[0], 32.0);
        assert_eq!(settings.frame.column_widths[1], 55.0);
        assert_eq!(settings.frame.monitor_refresh_rate, 1);
        assert_eq!(settings.cache.memory_limit_mb, Some(16));
        assert_eq!(settings.cache.full_policy, "evict-oldest");
        assert_eq!(settings.log.max_rows, 100);
        assert_eq!(settings.log.time_format, "relative");
        assert!(settings.log.levels.is_empty());
        assert_eq!(settings.chart.time_format, "relative-seconds");
        assert_eq!(settings.chart.view_mode, "overlay");
        assert_eq!(settings.chart.y_axis_viewport_width, 160.0);
    }
}
