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

#[derive(Clone, Default)]
pub struct RuntimeLogFilter {
    state: Arc<RwLock<RuntimeLogState>>,
}

#[derive(Default)]
struct RuntimeLogState {
    levels: HashSet<String>,
    max_rows: usize,
    entries: VecDeque<String>,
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

    pub fn entries(&self) -> Vec<String> {
        self.state.read().entries.iter().cloned().collect()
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
        let mut entry = format!("{} {}", metadata.level(), metadata.target());
        if let Some(message) = visitor.message {
            entry.push_str(": ");
            entry.push_str(&message);
        }
        for field in visitor.fields {
            entry.push(' ');
            entry.push_str(&field);
        }

        let mut state = self.state.write();
        if state.max_rows == 0 {
            state.max_rows = LogSettings::default().max_rows;
        }
        state.entries.push_back(entry);
        while state.entries.len() > state.max_rows {
            state.entries.pop_front();
        }
    }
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
        assert!(entries[0].contains("second"));
        assert!(entries[1].contains("third"));

        filter.clear();
        assert!(filter.entries().is_empty());
    }
}
