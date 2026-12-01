use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Error)]
pub enum AppendError {
    #[error("series is not registered")]
    UnknownSeries,
    #[error("out-of-order timestamp: last={last}, got={got}")]
    OutOfOrder { last: f64, got: f64 },
    #[error("series metadata differs from registration")]
    MetaMismatch,
    #[error("series precision differs from registration")]
    PrecisionMismatch,
}
