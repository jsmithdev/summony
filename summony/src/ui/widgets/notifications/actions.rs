//! User-intent handling (D11b): turns `Action`s from the panel into
//! daemon mutations and snapshot updates on the background task.

use std::collections::HashMap;

use zbus::wire::Variant;

use super::dbus::{MakoCmdProxy, dunst_cmd};
use super::read::read_state;
use super::state::Backend;
use super::task::set_unavailable;
use super::{Action, NotifInner};

/// User intents from the panel (D11b).
pub(super) async fn handle_action(inner: &NotifInner, action: Action) {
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
        Action::ClearHistory => ("Clear history", clear_history(&conn, &backend).await),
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
