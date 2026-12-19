//! Background task (D8): the tokio loop that polls NetworkManager and
//! handles user intents on the daemon's runtime.

use std::sync::Arc;

use crate::ui::widgets::post_refresh;

use super::actions;
use super::read::read_state;
use super::{Backend, POLL, WifiInner};

/// The background loop: poll on an interval, handle intents as they
/// arrive, and post a refresh after each (D8).
pub(super) async fn run(inner: Arc<WifiInner>, id: &'static str) {
    let Some(mut rx) = inner.actions_rx.lock().ok().and_then(|mut g| g.take()) else {
        return;
    };
    let mut interval = tokio::time::interval(POLL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut scans = tokio::time::interval_at(
        tokio::time::Instant::now() + std::time::Duration::from_secs(3),
        std::time::Duration::from_secs(30),
    );
    scans.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = inner.cancel.cancelled() => break,
            _ = interval.tick() => {
                poll(&inner).await;
                post_refresh(id);
            }
            _ = scans.tick() => {
                let should_scan = inner.snapshot.read().ok().is_some_and(|snap| {
                    snap.backend == Some(Backend::Iwd) && snap.wireless_enabled
                });
                if should_scan && let Ok(conn) = zbus::Connection::system().await {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), super::iwd::scan(&conn)).await;
                }
            }
            maybe_action = rx.recv() => {
                let Some(action) = maybe_action else {
                    break;
                };
                actions::handle_action(&inner, action).await;
                post_refresh(id);
            }
        }
    }
}

/// Re-read NetworkManager and publish a fresh snapshot (D8).
pub(super) async fn poll(inner: &WifiInner) {
    let conn = match zbus::Connection::system().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    let result = match read_state(&conn).await {
        Err(reason) if reason == "NetworkManager is not running" => super::iwd::read_state(&conn)
            .await
            .map(|state| (Backend::Iwd, state)),
        result => result.map(|state| (Backend::NetworkManager, state)),
    };
    match result {
        Ok((backend, state)) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            snap.available = true;
            snap.backend = Some(backend);
            snap.wireless_enabled = state.wireless_enabled;
            snap.current = state.current;
            snap.networks = state.networks;
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

/// Mark the widget unavailable, surfacing the reason only once (D8).
pub(super) fn set_unavailable(inner: &WifiInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.available && snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.available = false;
    snap.backend = None;
    snap.networks.clear();
    snap.current = None;
}
