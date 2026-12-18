//! Provider search (C2, C4, C9): route `/`-prefixed queries to the
//! external search tool, falling back to the local index.

use tokio_util::sync::CancellationToken;
use tracing::info;

use crate::item::Item;
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

use super::external::search_external;
use super::index::build_index;
use super::items::items_from_index;
use super::{FilesProvider, ID};

impl FilesProvider {
    async fn ensure_fallback_index(&self, cancel: CancellationToken) {
        let roots = self.roots.clone();
        let max_depth = self.max_depth;
        let ignore = self.ignore.clone();
        let index = self.index.clone();
        let initialized = self.fallback_loaded.clone();
        let build = tokio::task::spawn_blocking(move || {
            initialized.get_or_init(|| {
                let built = build_index(&roots, max_depth, &ignore);
                info!(
                    files = built.len(),
                    "files: external search empty; local fallback indexed"
                );
                *index.write().unwrap_or_else(|p| p.into_inner()) = built;
            });
        });
        tokio::select! {
            _ = cancel.cancelled() => {},
            result = build => {
                if let Err(error) = result {
                    tracing::warn!(%error, "files: local fallback indexing failed");
                }
            }
        }
    }
}

impl Provider for FilesProvider {
    fn id(&self) -> &str {
        ID
    }

    /// The index can hold hundreds of thousands of paths — the 1 s slow
    /// class (C1) keeps a full scan from timing out on large trees.
    fn speed(&self) -> Speed {
        Speed::Slow
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            // File search is routed via the `/` prefix (C9); bare queries
            // are app search and must not surface files.
            if query.target.as_deref() != Some(ID) {
                return Vec::new();
            }
            if query.is_empty() {
                if self.search_tool.is_some() {
                    self.ensure_fallback_index(cancel.clone()).await;
                }
                let index = self.index.read().unwrap_or_else(|p| p.into_inner());
                return items_from_index(&index, query, cancel);
            }
            if let Some(tool) = &self.search_tool {
                let items =
                    search_external(tool, &query.text, &self.roots, &self.ignore, cancel.clone())
                        .await;
                if !items.is_empty() {
                    return items;
                }
                if cancel.is_cancelled() {
                    return Vec::new();
                }
                self.ensure_fallback_index(cancel.clone()).await;
            }
            // The scan below has no await points, so holding the read
            // guard avoids cloning a potentially huge index per query.
            let index = self.index.read().unwrap_or_else(|p| p.into_inner());
            items_from_index(&index, query, cancel)
        })
    }
}
