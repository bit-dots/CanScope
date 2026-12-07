use std::collections::{HashSet, VecDeque};
use std::fmt::Debug;
use std::sync::Arc;

use canscope_app_core::LogSettings;
use parking_lot::RwLock;
use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, Layer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeLogEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub level: String,
    pub target: String,
    pub message: String,
    pub details: String,
}

#[derive(Clone, Default)]
pub struct RuntimeLogFilter {
    state: Arc<RwLock<RuntimeLogState>>,
}

#[derive(Default)]
struct RuntimeLogState {
    levels: HashSet<String>,
    max_rows: usize,
    time_format: String,
    next_id: u64,
    entries: VecDeque<RuntimeLogEntry>,
}

#[derive(Default)]
struct LogVisitor {
    message: Option<String>,
    fields: Vec<String>,
}

impl Visit for LogVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let value = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(value.trim_matches('"').to_owned());
        } else {
            self.fields.push(format!("{}={value}", field.name()));
        }
    }
}

impl RuntimeLogFilter {
    pub fn update(&self, settings: &LogSettings) {
        let mut state = self.state.write();
        state.levels = settings.levels.iter().cloned().collect();
        state.max_rows = settings.max_rows.max(1);
        state.time_format.clone_from(&settings.time_format);
        while state.entries.len() > state.max_rows {
            state.entries.pop_front();
        }
    }

    fn allows(&self, level: &str) -> bool {
        self.state
            .read()
            .levels
            .iter()
            .any(|configured| configured.eq_ignore_ascii_case(level))
    }

    pub fn entries(&self) -> Vec<RuntimeLogEntry> {
        self.state.read().entries.iter().cloned().collect()
    }

    pub fn max_rows(&self) -> usize {
        self.state.read().max_rows
    }

    pub fn time_format(&self) -> String {
        self.state.read().time_format.clone()
    }

    pub fn export_csv(&self) -> String {
        let entries = self.entries();
        let mut csv =
            String::from("\u{feff}\"时间\",\"等级\",\"来源\",\"消息\",\"重复次数\",\"详情\"\r\n");
        for entry in entries {
            use std::fmt::Write as _;
            let timestamp = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(
                entry.timestamp_ms.min(i64::MAX as u64) as i64,
            )
            .map(|timestamp| timestamp.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
            .unwrap_or_default();
            let level = if entry.level == "warn" {
                "warning"
            } else {
                &entry.level
            };
            let _ = writeln!(
                csv,
                "{},{},{},{},{},{}\r",
                csv_field(&timestamp),
                csv_field(level),
                csv_field(&entry.target),
                csv_field(&entry.message),
                csv_field("1"),
                csv_field(&entry.details)
            );
        }
        csv
    }

    pub fn clear(&self) {
        self.state.write().entries.clear();
    }
}

impl<S> Layer<S> for RuntimeLogFilter
where
    S: Subscriber,
{
    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        self.allows(metadata.level().as_str())
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut visitor = LogVisitor::default();
        event.record(&mut visitor);

        let metadata = event.metadata();
        let mut state = self.state.write();
        if state.max_rows == 0 {
            let settings = LogSettings::default();
            state.max_rows = settings.max_rows;
            state.time_format = settings.time_format;
        }
        state.next_id = state.next_id.saturating_add(1);
        let id = state.next_id;
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        state.entries.push_back(RuntimeLogEntry {
            id,
            timestamp_ms,
            level: metadata.level().as_str().to_ascii_lowercase(),
            target: metadata.target().to_owned(),
            message: visitor
                .message
                .unwrap_or_else(|| metadata.name().to_owned()),
            details: visitor.fields.join(" "),
        });
        while state.entries.len() > state.max_rows {
            state.entries.pop_front();
        }
    }
}

fn csv_field(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub fn initialize() -> RuntimeLogFilter {
    let runtime_filter = RuntimeLogFilter::default();
    runtime_filter.update(&LogSettings::default());
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("trace"));
    tracing_subscriber::registry()
        .with(env_filter)
        .with(runtime_filter.clone())
        .with(tracing_subscriber::fmt::layer())
        .init();
    runtime_filter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_filter_tracks_selected_levels() {
        let filter = RuntimeLogFilter::default();
        let settings = LogSettings {
            levels: vec!["error".into(), "debug".into()],
            ..LogSettings::default()
        };
        filter.update(&settings);

        assert!(filter.allows("error"));
        assert!(filter.allows("debug"));
        assert!(filter.allows(tracing::Level::ERROR.as_str()));
        assert!(!filter.allows("warn"));
        assert!(!filter.allows("info"));
        assert!(!filter.allows("trace"));
    }

    #[test]
    fn runtime_log_buffer_respects_configured_limit_and_can_be_cleared() {
        let filter = RuntimeLogFilter::default();
        filter.update(&LogSettings {
            max_rows: 2,
            ..LogSettings::default()
        });

        tracing::dispatcher::with_default(
            &tracing::Dispatch::new(tracing_subscriber::registry().with(filter.clone())),
            || {
                tracing::info!("first");
                tracing::info!("second");
                tracing::info!("third");
            },
        );

        let entries = filter.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].message, "second");
        assert_eq!(entries[1].message, "third");

        filter.clear();
        assert!(filter.entries().is_empty());
    }

    #[test]
    fn csv_export_escapes_quotes_and_commas() {
        let filter = RuntimeLogFilter::default();
        filter.update(&LogSettings::default());

        tracing::dispatcher::with_default(
            &tracing::Dispatch::new(tracing_subscriber::registry().with(filter.clone())),
            || tracing::info!(detail = "a,b", "a \"quoted\" message"),
        );

        let csv = filter.export_csv();
        assert!(csv.starts_with("\u{feff}\"时间\",\"等级\",\"来源\",\"消息\""));
        assert!(csv.contains("\"a \"\"quoted\"\" message\""));
        assert!(csv.contains("\"detail=\"\"a,b\"\"\""));
        assert!(csv.ends_with("\r\n"));
    }
}
