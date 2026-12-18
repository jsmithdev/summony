//! Watch the app dirs and rebuild the index on change (C3).

use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::Watcher;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use super::AppsProvider;
use super::index::build_index;

impl AppsProvider {
    /// Watch the app dirs and rebuild the index on change (C3).
    pub async fn watch(self: &Arc<Self>, cancel: CancellationToken) {
        let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            watcher_config(),
        ) {
            Ok(w) => w,
            Err(e) => {
                warn!("apps: watcher unavailable: {e}");
                return;
            }
        };
        for dir in &self.dirs {
            if dir.is_dir()
                && let Err(e) = watcher.watch(dir, notify::RecursiveMode::Recursive)
            {
                warn!("apps: cannot watch {}: {e}", dir.display());
            }
        }
        info!(
            "apps: watching {} dir(s) for .desktop changes",
            self.dirs.len()
        );

        let debounce = Duration::from_millis(300);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = rx.recv() => {
                    let Some(res) = res else { break };
                    match res {
                        Ok(event) if affects_index(&event) => {
                            tokio::time::sleep(debounce).await;
                            if cancel.is_cancelled() {
                                break;
                            }
                            let t0 = Instant::now();
                            let index = build_index(&self.dirs);
                            let count = index.len();
                            *self.index.write().unwrap_or_else(|p| p.into_inner()) = index;
                            debug!(apps = count, elapsed = ?t0.elapsed(), "apps: index refreshed");
                        }
                        Ok(_) => {}
                        Err(e) => warn!("apps: watcher error: {e}"),
                    }
                }
            }
        }
    }
}

pub(super) fn watcher_config() -> notify::Config {
    notify::Config::default().with_event_kinds(notify::EventKindMask::CORE)
}

pub(super) fn affects_index(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Create(_) | notify::EventKind::Modify(_) | notify::EventKind::Remove(_)
    )
}
