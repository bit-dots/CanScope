use std::fs;
use std::path::PathBuf;

use canscope_app_core::{UI_LAYOUT_VERSION, UiLayout};
use directories::ProjectDirs;

pub fn layout_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope")
        .map(|dirs| dirs.config_dir().join("ui-layout.json"))
}

pub fn cache_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope").map(|dirs| dirs.cache_dir().to_path_buf())
}

pub fn load_layout() -> Option<UiLayout> {
    let path = layout_path()?;
    let json = fs::read_to_string(path).ok()?;
    let layout = UiLayout::from_json(&json).ok()?;
    (layout.version == UI_LAYOUT_VERSION).then_some(layout)
}

pub fn save_layout(layout: &UiLayout) -> bool {
    let path = match layout_path() {
        Some(path) => path,
        None => return false,
    };
    let parent = match path.parent() {
        Some(parent) => parent,
        None => return false,
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let json = match layout.to_json() {
        Ok(json) => json,
        Err(error) => {
            tracing::warn!(error = %error, "failed to serialize UI layout");
            return false;
        }
    };
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, json).is_err() {
        return false;
    }
    fs::rename(temp, path).is_ok()
}
