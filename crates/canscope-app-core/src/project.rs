use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterConfigJson {
    pub can_id: String,
    pub time_start: String,
    pub time_end: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSignalJson {
    pub bus_id: u8,
    pub can_id: u32,
    pub is_extended: bool,
    pub signal_name: String,
    pub unit: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub visible: bool,
}

impl Default for ChartSignalJson {
    fn default() -> Self {
        Self {
            bus_id: 0,
            can_id: 0,
            is_extended: false,
            signal_name: String::new(),
            unit: String::new(),
            min: None,
            max: None,
            visible: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbcBinding {
    pub bus_id: u8,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceChannelMapping {
    pub source_bus_id: u8,
    pub logical_bus_id: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChannelMapping {
    pub file_path: String,
    pub mappings: Vec<SourceChannelMapping>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntryJson {
    pub file_path: String,
    pub enabled: bool,
    pub play_start_offset: f64,
    pub play_end_offset: Option<f64>,
    pub channel_mappings: Vec<SourceChannelMapping>,
}

impl Default for PlaylistEntryJson {
    fn default() -> Self {
        Self {
            file_path: String::new(),
            enabled: true,
            play_start_offset: 0.0,
            play_end_offset: None,
            channel_mappings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartViewJson {
    pub time_format: String,
    pub view_mode: String,
    pub grid_enabled: bool,
    pub sample_markers: bool,
    pub snap_to_samples: bool,
    pub y_auto_fit: bool,
    pub y_axis_viewport_width: f32,
}

impl Default for ChartViewJson {
    fn default() -> Self {
        Self {
            time_format: "relative-seconds".into(),
            view_mode: "overlay".into(),
            grid_enabled: true,
            sample_markers: false,
            snap_to_samples: true,
            y_auto_fit: true,
            y_axis_viewport_width: 56.0,
        }
    }
}

impl ChartViewJson {
    pub fn apply_to_state(&self, view: &mut crate::ChartViewState) {
        view.lanes = if self.view_mode == "stacked" {
            crate::LaneMode::Split
        } else {
            crate::LaneMode::Overlay
        };
        view.time_format = match self.time_format.as_str() {
            "absolute" => crate::TimeFormat::Absolute,
            "relative-days" => crate::TimeFormat::RelativeDays,
            _ => crate::TimeFormat::RelativeSecs,
        };
        view.grid_enabled = self.grid_enabled;
        view.sample_markers = self.sample_markers;
        view.snap_to_samples = self.snap_to_samples;
        view.y_auto_fit = self.y_auto_fit;
        view.y_axis_viewport_width = if self.y_axis_viewport_width.is_finite() {
            self.y_axis_viewport_width.clamp(40.0, 160.0)
        } else {
            Self::default().y_axis_viewport_width
        };
        if view.y_auto_fit {
            view.y.0.clear();
        }
    }

    pub fn update_from_state(&mut self, view: &crate::ChartViewState) {
        self.view_mode = match view.lanes {
            crate::LaneMode::Overlay => "overlay",
            crate::LaneMode::Split => "stacked",
        }
        .into();
        self.time_format = match view.time_format {
            crate::TimeFormat::Absolute => "absolute",
            crate::TimeFormat::RelativeSecs => "relative-seconds",
            crate::TimeFormat::RelativeDays => "relative-days",
        }
        .into();
        self.grid_enabled = view.grid_enabled;
        self.sample_markers = view.sample_markers;
        self.snap_to_samples = view.snap_to_samples;
        self.y_auto_fit = view.y_auto_fit;
        self.y_axis_viewport_width = view.y_axis_viewport_width;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfig {
    pub name: String,
    pub dbc_bindings: Vec<DbcBinding>,
    pub dbc_conflict_policy: crate::DbcConflictPolicy,
    pub dbc_resources: Vec<String>,
    pub channel_ids: Vec<u8>,
    pub disabled_channel_ids: Vec<u8>,
    pub channel_mappings: Vec<FileChannelMapping>,
    pub last_position: f64,
    pub filters: FilterConfigJson,
    pub chart_signals: Vec<ChartSignalJson>,
    pub created_at: String,
    pub modified_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist: Option<Vec<PlaylistEntryJson>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart_view: Option<ChartViewJson>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            name: "未命名工程".to_string(),
            dbc_bindings: Vec::new(),
            dbc_conflict_policy: crate::DbcConflictPolicy::default(),
            dbc_resources: Vec::new(),
            channel_ids: Vec::new(),
            disabled_channel_ids: Vec::new(),
            channel_mappings: Vec::new(),
            last_position: 0.0,
            filters: FilterConfigJson::default(),
            chart_signals: Vec::new(),
            created_at: String::new(),
            modified_at: String::new(),
            playlist: None,
            chart_view: None,
        }
    }
}

impl ProjectConfig {
    pub fn merge_runtime_owned_fields_from(&mut self, runtime: &Self) {
        self.dbc_bindings.clone_from(&runtime.dbc_bindings);
        self.dbc_conflict_policy = runtime.dbc_conflict_policy;
        self.dbc_resources.clone_from(&runtime.dbc_resources);
        self.channel_ids.clone_from(&runtime.channel_ids);
        self.disabled_channel_ids
            .clone_from(&runtime.disabled_channel_ids);
        self.channel_mappings.clone_from(&runtime.channel_mappings);
        self.last_position = runtime.last_position;
        self.playlist.clone_from(&runtime.playlist);
    }

    pub fn merge_editor_owned_fields_from(&mut self, editor: &Self) {
        self.name.clone_from(&editor.name);
        self.filters.clone_from(&editor.filters);
        self.chart_signals.clone_from(&editor.chart_signals);
        self.created_at.clone_from(&editor.created_at);
        self.modified_at.clone_from(&editor.modified_at);
        self.chart_view.clone_from(&editor.chart_view);
    }

    pub fn normalize(&mut self) {
        self.channel_ids.retain(|channel| *channel < 16);
        self.channel_ids.sort_unstable();
        self.channel_ids.dedup();
        self.disabled_channel_ids
            .retain(|channel| self.channel_ids.contains(channel));
        self.disabled_channel_ids.sort_unstable();
        self.disabled_channel_ids.dedup();

        self.dbc_resources.sort();
        self.dbc_resources.dedup();
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut project: Self = serde_json::from_str(json)?;
        project.normalize();
        Ok(project)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProjectEntry {
    pub name: String,
    pub path: String,
    pub opened_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_round_trips_current_schema() {
        let project = ProjectConfig {
            name: "current".into(),
            playlist: Some(vec![PlaylistEntryJson {
                file_path: "trace.asc".into(),
                ..PlaylistEntryJson::default()
            }]),
            ..ProjectConfig::default()
        };
        assert_eq!(
            ProjectConfig::from_json(&project.to_json().unwrap()).unwrap(),
            project
        );
    }

    #[test]
    fn project_deserialization_rejects_missing_current_fields() {
        assert!(ProjectConfig::from_json(r#"{"name":"incomplete"}"#).is_err());
    }

    #[test]
    fn project_field_merges_preserve_the_other_owner() {
        let runtime = ProjectConfig {
            dbc_resources: vec!["engine.dbc".into()],
            channel_ids: vec![2],
            playlist: Some(vec![PlaylistEntryJson {
                file_path: "trace.asc".into(),
                ..PlaylistEntryJson::default()
            }]),
            ..ProjectConfig::default()
        };
        let editor = ProjectConfig {
            name: "work".into(),
            filters: FilterConfigJson {
                can_id: "0x100".into(),
                ..FilterConfigJson::default()
            },
            ..ProjectConfig::default()
        };
        let mut merged = editor.clone();

        merged.merge_runtime_owned_fields_from(&runtime);
        merged.merge_editor_owned_fields_from(&editor);

        assert_eq!(merged.name, "work");
        assert_eq!(merged.filters.can_id, "0x100");
        assert_eq!(merged.dbc_resources, vec!["engine.dbc"]);
        assert_eq!(merged.channel_ids, vec![2]);
        assert_eq!(merged.playlist.as_ref().unwrap()[0].file_path, "trace.asc");
    }
}
