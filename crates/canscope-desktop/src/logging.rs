use std::collections::HashSet;
use std::sync::Arc;

use canscope_app_core::LogSettings;
use parking_lot::RwLock;
use tracing::{Metadata, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, Layer};

#[derive(Clone, Default)]
pub struct RuntimeLogFilter {
    levels: Arc<RwLock<HashSet<String>>>,
}

impl RuntimeLogFilter {
    pub fn update(&self, settings: &LogSettings) {
        *self.levels.write() = settings.levels.iter().cloned().collect();
    }

    fn allows(&self, level: &str) -> bool {
        self.levels
            .read()
            .iter()
            .any(|configured| configured.eq_ignore_ascii_case(level))
    }
}

impl<S> Layer<S> for RuntimeLogFilter
where
    S: Subscriber,
{
    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        self.allows(metadata.level().as_str())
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
}
