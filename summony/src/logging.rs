//! Logging setup (A3): `tracing` with an env filter (`RUST_LOG`), defaulting
//! to `info`.

use tracing_subscriber::EnvFilter;

/// Install the process-wide tracing subscriber (idempotent).
pub fn init() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
