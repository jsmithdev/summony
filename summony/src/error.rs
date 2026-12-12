//! Application-wide error type (A3).
//!
//! One error type for the whole binary; `?`-friendly via `From` impls.

use std::path::PathBuf;

/// Errors surfaced by the daemon and the client.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("failed to parse config at {path}: {message}")]
    Config { path: PathBuf, message: String },

    #[error("IPC error: {0}")]
    Ipc(String),

    #[error("D-Bus error: {0}")]
    Dbus(#[from] zbus::Error),

    #[error("GLib error: {0}")]
    Glib(#[from] glib::Error),

    #[error("{0}")]
    Other(String),
}

impl AppError {
    /// Build an [`AppError::Ipc`] from any message.
    pub fn ipc(msg: impl Into<String>) -> Self {
        Self::Ipc(msg.into())
    }
}
