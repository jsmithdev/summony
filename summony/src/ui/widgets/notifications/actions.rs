//! User-intent handling (D11b): turns `Action`s from the panel into
//! daemon mutations and snapshot updates on the background task.

use std::collections::HashMap;

use tracing::warn;
use zbus::wire::Variant;

use super::dbus::{MakoCmdProxy, dunst_cmd};
use super::history;
use super::read::read_state;
use super::state::{Backend, Entry};
use super::task::{set_unavailable, sync_history};
use super::{Action, NotifInner};

/// User intents from the panel (D11b).
pub(super) async fn handle_action(inner: &NotifInner, action: Action) {
    // D15: per-entry dismiss is best-effort remote + always local — it
    // must work even with no daemon running (the store hides it), so it
    // bypasses the supported-backend gate below.
    if let Action::DismissEntry(entry) = action {
        dismiss_entry(inner, entry).await;
        return;
    }
    let backend = {
        let Ok(snap) = inner.snapshot.read() else {
            return;
        };
        snap.backend.clone()
    };
    if !backend.supported() {
        return;
    }
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    let (what, result) = match action {
        Action::DismissAll => ("Dismiss all", dismiss_all(&conn, &backend).await),
        Action::ClearHistory => {
            let result = clear_history(&conn, &backend).await;
            // D15: clearing the daemon's history is user intent to wipe the
            // record — clear the store too. Dunst-only in practice: mako
            // has no clear-history API, so `result` is an error there and
            // the store survives.
            if result.is_ok() {
                history::shared().clear();
            }
            ("Clear history", result)
        }
        Action::DismissEntry(_) => unreachable!("DismissEntry handled above"),
    };
    let ok = result.is_ok();
    finish_action(inner, what, result);
    // Re-read so the panel reflects the daemon's new state immediately.
    if ok && let Ok(backend) = read_state(&conn).await {
        let Ok(mut snap) = inner.snapshot.write() else {
            return;
        };
        snap.backend = backend;
    }
}

/// Dismiss a single entry (D15). The asymmetry is deliberate: mako has
/// `DismissNotifications`, so the daemon is asked to dismiss too
/// (best-effort — a failure only warns); dunst has no per-entry op, so
/// on dunst this is a local hide. The store mark is what the UI renders
/// and is what survives a restart; the remote call just keeps the
/// daemon's own state in sync.
async fn dismiss_entry(inner: &NotifInner, entry: Entry) {
    let backend = {
        let Ok(snap) = inner.snapshot.read() else {
            return;
        };
        snap.backend.clone()
    };
    let mut remote_ok = false;
    if matches!(backend, Backend::Mako { .. }) {
        match zbus::Connection::session().await {
            Ok(conn) => match mako_dismiss(&conn, &entry).await {
                Ok(()) => remote_ok = true,
                Err(e) => warn!("mako dismiss failed (hiding locally): {e}"),
            },
            Err(e) => warn!("mako dismiss skipped, no session bus: {e}"),
        }
    }
    // The local hide is authoritative for the UI (D15).
    history::shared().mark_dismissed(entry.fingerprint());
    if let Ok(mut snap) = inner.snapshot.write() {
        sync_history(&mut snap);
    }
    // Only re-read the daemon when the remote dismiss landed: it changes
    // the displayed count and the bell badge.
    if !remote_ok {
        return;
    }
    if let Ok(conn) = zbus::Connection::session().await
        && let Ok(backend) = read_state(&conn).await
        && let Ok(mut snap) = inner.snapshot.write()
    {
        snap.backend = backend;
    }
}

/// Dismiss one notification on mako (D15): `DismissNotifications` with
/// the entry's id and app. Errors are the caller's to swallow or surface.
pub(super) async fn mako_dismiss(conn: &zbus::Connection, entry: &Entry) -> Result<(), String> {
    let Some(id) = entry.id.and_then(|id| u32::try_from(id).ok()) else {
        return Err("entry has no dismissible id".to_string());
    };
    let mako = MakoCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let mut args: HashMap<String, Variant<'_>> = HashMap::new();
    args.insert("id".to_string(), Variant::from(id));
    args.insert("app".to_string(), Variant::from(entry.app.clone()));
    mako.dismiss_notifications(args)
        .await
        .map_err(|e| e.to_string())
}

fn finish_action(inner: &NotifInner, what: &str, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = match result {
        Ok(()) => String::new(),
        Err(e) => format!("{what} failed: {e}"),
    };
}

/// Dismiss all currently displayed notifications (D11b).
pub(super) async fn dismiss_all(conn: &zbus::Connection, backend: &Backend) -> Result<(), String> {
    match backend {
        Backend::Dunst { .. } => dunst_cmd(conn)
            .await
            .map_err(|e| e.to_string())?
            .notification_close_all()
            .await
            .map_err(|e| e.to_string()),
        Backend::Mako { .. } => {
            let mako = MakoCmdProxy::builder(conn)
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
                .map_err(|e| e.to_string())?;
            let mut args: HashMap<String, Variant<'_>> = HashMap::new();
            args.insert("all".to_string(), Variant::from(true));
            mako.dismiss_notifications(args)
                .await
                .map_err(|e| e.to_string())
        }
        _ => Err("no supported daemon".to_string()),
    }
}

/// Clear the daemon's history (D11b) — dunst-only; mako has no such API.
pub(super) async fn clear_history(
    conn: &zbus::Connection,
    backend: &Backend,
) -> Result<(), String> {
    match backend {
        Backend::Dunst { .. } => dunst_cmd(conn)
            .await
            .map_err(|e| e.to_string())?
            .notification_clear_history()
            .await
            .map_err(|e| e.to_string()),
        _ => Err("this daemon does not support clearing history".to_string()),
    }
}
