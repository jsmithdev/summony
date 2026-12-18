//! Applications provider (C3): indexes `.desktop` files from the XDG
//! application directories, pre-indexes at daemon start, and refreshes on
//! file changes.

mod dirs;
mod entry;
mod index;
mod items;
mod parse;
mod search;
mod util;
mod watch;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use tracing::info;

use crate::usage::UsageStats;

use self::dirs::app_dirs;
use self::entry::AppEntry;
use self::index::build_index;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "apps";

/// Indexes installed applications from the XDG app dirs (C3).
pub struct AppsProvider {
    index: Arc<RwLock<Vec<AppEntry>>>,
    dirs: Vec<PathBuf>,
    usage: Arc<UsageStats>,
}

impl AppsProvider {
    /// Build the provider, indexing all XDG app dirs (C3: pre-index at
    /// daemon start).
    pub fn new(usage: Arc<UsageStats>) -> Arc<Self> {
        let dirs = app_dirs();
        Self::with_dirs(dirs, usage)
    }

    /// Build over explicit directories (tests).
    pub fn with_dirs(dirs: Vec<PathBuf>, usage: Arc<UsageStats>) -> Arc<Self> {
        let t0 = Instant::now();
        let index = build_index(&dirs);
        info!(apps = index.len(), elapsed = ?t0.elapsed(), "apps: indexed");
        Arc::new(Self {
            index: Arc::new(RwLock::new(index)),
            dirs,
            usage,
        })
    }

    /// Number of indexed apps.
    pub fn len(&self) -> usize {
        self.index.read().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
