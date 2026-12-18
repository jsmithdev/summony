//! Files provider (C4): indexes `file_index_dirs` (depth/ignore rules),
//! refreshes incrementally via `notify`, searches with nucleo.

mod events;
mod external;
mod glob;
mod index;
mod items;
mod recoll;
mod search;
mod search_tool;
mod watch;

#[cfg(test)]
mod tests;

pub use glob::glob_match;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use tracing::info;

use self::index::build_index;
use self::search_tool::SearchTool;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "files";

/// Maximum results returned for a query (C2 caps the final list at 10).
pub(super) const MAX_RESULTS: usize = 25;

/// Files provider (C4).
pub struct FilesProvider {
    /// path → file name.
    index: Arc<RwLock<HashMap<PathBuf, String>>>,
    roots: Vec<PathBuf>,
    max_depth: u32,
    ignore: Vec<String>,
    search_tool: Option<SearchTool>,
    fallback_loaded: Arc<std::sync::OnceLock<()>>,
}

impl FilesProvider {
    /// Build the provider and index `roots` (C4: pre-index at daemon
    /// start — heavy, call via `spawn_blocking`).
    pub fn new(roots: &[PathBuf], max_depth: u32, ignore: &[String]) -> Arc<Self> {
        Self::new_with_search_tool(roots, max_depth, ignore, SearchTool::discover())
    }

    fn new_with_search_tool(
        roots: &[PathBuf],
        max_depth: u32,
        ignore: &[String],
        search_tool: Option<SearchTool>,
    ) -> Arc<Self> {
        let t0 = Instant::now();
        let index = if let Some(tool) = &search_tool {
            info!(binary = %tool.binary.display(), "files: using system search tool");
            HashMap::new()
        } else {
            build_index(roots, max_depth, ignore)
        };
        if search_tool.is_none() {
            info!(files = index.len(), elapsed = ?t0.elapsed(), "files: indexed");
        }
        Arc::new(Self {
            index: Arc::new(RwLock::new(index)),
            roots: roots.to_vec(),
            max_depth,
            ignore: ignore.to_vec(),
            search_tool,
            fallback_loaded: Arc::new(std::sync::OnceLock::new()),
        })
    }

    /// Number of indexed files.
    pub fn len(&self) -> usize {
        self.index.read().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
