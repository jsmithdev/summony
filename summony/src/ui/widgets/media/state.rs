//! Shared widget state (D7/D10): the background task writes a
//! `Snapshot`, the main thread reads it on refresh.

use std::sync::{Mutex, RwLock};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;

use super::mpris::{self, PlayerInfo};

/// UI-facing state: the last read player list plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) available: bool,
    pub(super) players: Vec<PlayerInfo>,
    pub(super) selected: Option<String>,
    pub(super) status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
pub(super) enum Action {
    Select { bus_name: String },
    PlayPause,
    Next,
    Previous,
}

pub(super) struct MediaInner {
    pub(super) cancel: CancellationToken,
    pub(super) actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    pub(super) actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    pub(super) snapshot: RwLock<Snapshot>,
}

/// Re-read MPRIS and publish a fresh snapshot (D10).
pub(super) async fn poll(inner: &MediaInner) {
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    match mpris::read_state(&conn).await {
        Ok(players) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            let was_available = snap.available;
            snap.available = true;
            // Keep the current selection while that player still exists;
            // otherwise (re-)select the first player.
            let still_there = snap
                .selected
                .as_deref()
                .is_some_and(|sel| players.iter().any(|p| p.bus_name == sel));
            if !still_there {
                snap.selected = players.first().map(|p| p.bus_name.clone());
            }
            snap.players = players;
            if !was_available {
                info!(
                    players = snap.players.len(),
                    "media: MPRIS players available"
                );
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

/// Mark the widget as unavailable, surfacing the first reason only.
pub(super) fn set_unavailable(inner: &MediaInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.available && snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.available = false;
    snap.players.clear();
    snap.selected = None;
}
