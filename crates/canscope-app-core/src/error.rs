use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AppCoreError {
    #[error("panel {0:?} was not found")]
    PanelNotFound(PanelId),
    #[error("chart panel already exists")]
    ChartAlreadyExists,
}

use crate::PanelId;
