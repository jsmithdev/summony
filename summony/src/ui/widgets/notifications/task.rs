//! Background task (D11b): the tokio loop that polls the notification
//! daemon and handles user intents on the daemon's runtime.

use std::sync::Arc;

use tracing::info;

use crate::ui::widgets::post_refresh;

use super::actions::handle_action;
use super::read::read_state;
use super::state::Backend;
use super::{NotifInner, POLL};

/// The background loop: poll on an interval, handle intents as they
/// arrive, and post a refresh after each (D11b).
pub(super) async fn run(inner: Arc<NotifInner>, id: &'static str) {
    let Some(mut rx) = inner.actions_rx.lock().ok().and_then(|mut g| g.take()) else {
        return;
    };
    let mut interval = tokio::time::interval(POLL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = inner.cancel.cancelled() => break,
            _ = interval.tick() => {
                poll(&inner).await;
                post_refresh(id);
            }
            maybe_action = rx.recv() => {
                let Some(action) = maybe_action else {
                    break;
                };
                handle_action(&inner, action).await;
                post_refresh(id);
            }
        }
    }
}

/// Re-read the daemon's state and publish a fresh snapshot (D11b).
async fn poll(inner: &NotifInner) {
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    match read_state(&conn).await {
        Ok(backend) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            if snap.backend != backend {
                if !snap.backend.supported() && backend.supported() {
                    info!(daemon = backend.name(), "notifications: daemon available");
                }
                snap.backend = backend;
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

/// Mark the widget unavailable, surfacing the reason only once (D11b).
pub(super) fn set_unavailable(inner: &NotifInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.backend = Backend::None;
}
