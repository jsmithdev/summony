//! Engine-wide error type (C1).

use std::path::PathBuf;

/// Errors surfaced by the engine and its providers.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("failed to load usage stats at {path}: {message}")]
    Usage { path: PathBuf, message: String },

    #[error("provider {provider}: {message}")]
    Provider { provider: String, message: String },
}
