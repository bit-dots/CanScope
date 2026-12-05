use std::fs;
use std::io;
use std::path::PathBuf;

use canscope_app_core::{
    AppSettings, ProjectConfig, RecentProjectEntry, UI_LAYOUT_VERSION, UiLayout,
};
use directories::ProjectDirs;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

const MAX_RECENT_PROJECTS: usize = 10;
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("application configuration directory is unavailable")]
    ConfigDirectoryUnavailable,
    #[error("failed to read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to parse {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("failed to serialize {path}: {source}")]
    Serialize {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

pub fn layout_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope")
        .map(|dirs| dirs.config_dir().join("ui-layout.json"))
}

pub fn settings_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope")
        .map(|dirs| dirs.config_dir().join("settings.json"))
}

pub fn cache_dir() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope").map(|dirs| dirs.cache_dir().to_path_buf())
}

pub fn load_settings() -> Option<AppSettings> {
    let path = settings_path()?;
    let json = fs::read_to_string(path).ok()?;
    match AppSettings::from_json(&json) {
        Ok(settings) => Some(settings),
        Err(error) => {
            tracing::warn!(error = %error, "failed to load application settings");
            None
        }
    }
}

pub fn save_settings(settings: &AppSettings) -> Result<(), ConfigError> {
    let path = settings_path().ok_or(ConfigError::ConfigDirectoryUnavailable)?;
    let json = settings
        .to_json()
        .map_err(|source| ConfigError::Serialize {
            path: path.clone(),
            source,
        })?;
    write_atomic(&path, json.as_bytes())
}

pub fn load_project(path: &std::path::Path) -> Result<ProjectConfig, ConfigError> {
    let json = fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    ProjectConfig::from_json(&json).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

pub fn save_project(path: &std::path::Path, project: &ProjectConfig) -> Result<(), ConfigError> {
    let json = project.to_json().map_err(|source| ConfigError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    write_atomic(path, json.as_bytes())
}

pub fn load_recent_projects() -> Result<Vec<RecentProjectEntry>, ConfigError> {
    let path = recent_projects_path().ok_or(ConfigError::ConfigDirectoryUnavailable)?;
    load_recent_projects_from(&path)
}

pub fn record_recent_project(
    project_path: &std::path::Path,
    name: &str,
) -> Result<Vec<RecentProjectEntry>, ConfigError> {
    let recent_path = recent_projects_path().ok_or(ConfigError::ConfigDirectoryUnavailable)?;
    record_recent_project_at(&recent_path, project_path, name)
}

fn record_recent_project_at(
    recent_path: &std::path::Path,
    project_path: &std::path::Path,
    name: &str,
) -> Result<Vec<RecentProjectEntry>, ConfigError> {
    let mut entries = load_recent_projects_from(recent_path)?;
    let project_path = canonical_or_original(project_path);
    let path = project_path.to_string_lossy().into_owned();
    entries
        .retain(|entry| canonical_or_original(std::path::Path::new(&entry.path)) != project_path);
    entries.insert(
        0,
        RecentProjectEntry {
            name: name.to_owned(),
            path,
            opened_at: current_timestamp(),
        },
    );
    entries.truncate(MAX_RECENT_PROJECTS);
    save_recent_projects_to(recent_path, &entries)?;
    Ok(entries)
}

pub fn remove_recent_project(
    path: &std::path::Path,
) -> Result<Vec<RecentProjectEntry>, ConfigError> {
    let recent_path = recent_projects_path().ok_or(ConfigError::ConfigDirectoryUnavailable)?;
    let mut entries = load_recent_projects_from(&recent_path)?;
    let path = canonical_or_original(path);
    entries.retain(|entry| canonical_or_original(std::path::Path::new(&entry.path)) != path);
    save_recent_projects_to(&recent_path, &entries)?;
    Ok(entries)
}

pub fn clear_recent_projects() -> Result<(), ConfigError> {
    let recent_path = recent_projects_path().ok_or(ConfigError::ConfigDirectoryUnavailable)?;
    save_recent_projects_to(&recent_path, &[])
}

fn recent_projects_path() -> Option<PathBuf> {
    ProjectDirs::from("com", "canscope", "CanScope")
        .map(|dirs| dirs.config_dir().join("recent_projects.json"))
}

fn load_recent_projects_from(
    path: &std::path::Path,
) -> Result<Vec<RecentProjectEntry>, ConfigError> {
    let json = match fs::read_to_string(path) {
        Ok(json) => json,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut entries: Vec<RecentProjectEntry> =
        serde_json::from_str(&json).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    let original_len = entries.len();
    entries.retain(|entry| std::path::Path::new(&entry.path).is_file());
    entries.truncate(MAX_RECENT_PROJECTS);
    if entries.len() != original_len {
        save_recent_projects_to(path, &entries)?;
    }
    Ok(entries)
}

fn save_recent_projects_to(
    path: &std::path::Path,
    entries: &[RecentProjectEntry],
) -> Result<(), ConfigError> {
    let json = serde_json::to_string_pretty(entries).map_err(|source| ConfigError::Serialize {
        path: path.to_path_buf(),
        source,
    })?;
    write_atomic(path, json.as_bytes())
}

fn write_atomic(path: &std::path::Path, contents: &[u8]) -> Result<(), ConfigError> {
    let parent = path.parent().ok_or_else(|| ConfigError::Write {
        path: path.to_path_buf(),
        source: io::Error::new(io::ErrorKind::InvalidInput, "path has no parent directory"),
    })?;
    fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })?;
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        sequence
    ));
    if let Err(source) = fs::write(&temp, contents) {
        let _ = fs::remove_file(&temp);
        return Err(ConfigError::Write { path: temp, source });
    }
    if let Err(source) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(ConfigError::Write {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

fn canonical_or_original(path: &std::path::Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub fn current_timestamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let days = seconds / 86_400;
    let seconds_of_day = seconds % 86_400;
    let shifted_days = days + 719_468;
    let era = shifted_days / 146_097;
    let day_of_era = shifted_days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

    fn test_directory() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "canscope_config_test_{}_{}_{}",
            std::process::id(),
            unique,
            NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn project_save_and_load_round_trip_with_legacy_normalization() {
        let directory = test_directory();
        let path = directory.join("project.canscope");
        let project = ProjectConfig::from_json(
            r#"{"name":"legacy","canLogPath":"trace.asc","dbcBindings":[{"busId":1,"path":"engine.dbc"}]}"#,
        )
        .unwrap();

        save_project(&path, &project).unwrap();

        let restored = load_project(&path).unwrap();
        assert_eq!(restored, project);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn current_timestamp_uses_legacy_utc_iso_format() {
        let timestamp = current_timestamp();
        assert_eq!(timestamp.len(), 20);
        assert_eq!(&timestamp[4..5], "-");
        assert_eq!(&timestamp[10..11], "T");
        assert_eq!(&timestamp[19..20], "Z");
    }

    #[test]
    fn recent_projects_prune_missing_files_deduplicate_and_limit_entries() {
        let directory = test_directory();
        let recent_path = directory.join("recent_projects.json");
        let project_directory = directory.join("projects");
        fs::create_dir_all(&project_directory).unwrap();
        let project_paths = (0..12)
            .map(|index| {
                let path = project_directory.join(format!("{index}.canscope"));
                fs::write(&path, "{}").unwrap();
                path
            })
            .collect::<Vec<_>>();
        let mut initial = project_paths[..11]
            .iter()
            .map(|path| RecentProjectEntry {
                name: path.file_stem().unwrap().to_string_lossy().into_owned(),
                path: path.to_string_lossy().into_owned(),
                opened_at: "1".into(),
            })
            .collect::<Vec<_>>();
        initial.push(RecentProjectEntry {
            name: "missing".into(),
            path: project_directory
                .join("missing.canscope")
                .to_string_lossy()
                .into_owned(),
            opened_at: "1".into(),
        });
        save_recent_projects_to(&recent_path, &initial).unwrap();

        let pruned = load_recent_projects_from(&recent_path).unwrap();
        assert_eq!(pruned.len(), 10);
        let updated = record_recent_project_at(&recent_path, &project_paths[0], "renamed").unwrap();

        assert_eq!(updated.len(), 10);
        assert_eq!(updated[0].name, "renamed");
        assert_eq!(
            updated[0].path,
            canonical_or_original(&project_paths[0]).to_string_lossy()
        );
        assert_eq!(
            updated
                .iter()
                .filter(|entry| {
                    entry.path == canonical_or_original(&project_paths[0]).to_string_lossy()
                })
                .count(),
            1
        );
        fs::remove_dir_all(directory).unwrap();
    }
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
