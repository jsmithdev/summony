//! Watch the index roots for filesystem changes (C4).

use std::sync::Arc;
use std::time::Duration;

use notify::Watcher;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;

use super::FilesProvider;

impl FilesProvider {
    /// Watch the roots and update the index incrementally (C4).
    pub async fn watch(self: &Arc<Self>, cancel: CancellationToken) {
        if self.search_tool.is_some() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            notify::Config::default().with_event_kinds(notify::EventKindMask::CORE),
        ) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("files: watcher unavailable: {e}");
                return;
            }
        };
        for root in &self.roots {
            if root.is_dir()
                && let Err(e) = watcher.watch(root, notify::RecursiveMode::Recursive)
            {
                tracing::warn!("files: cannot watch {}: {e}", root.display());
            }
        }
        info!("files: watching {} root(s) for changes", self.roots.len());

        let debounce = Duration::from_millis(300);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = rx.recv() => {
                    let Some(res) = res else { break };
                    match res {
                        Ok(event) => {
                            // Debounce, then apply the whole burst (C4).
                            tokio::time::sleep(debounce).await;
                            if cancel.is_cancelled() {
                                break;
                            }
                            let mut batch = vec![event];
                            while let Ok(Ok(more)) = rx.try_recv() {
                                batch.push(more);
                            }
                            self.apply_events(&batch);
                        }
                        Err(e) => tracing::warn!("files: watcher error: {e}"),
                    }
                }
            }
        }
    }
}
