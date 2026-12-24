//! User-intent handling (D9): turns `Action`s from the panel into BlueZ
//! mutations and snapshot updates on the background task.

use super::adapter::{
    DeviceOp, remove_device, set_powered, set_trusted, toggle_device, toggle_scan,
};
use super::{Action, BtInner, poll, set_unavailable};
use crate::ui::widgets::post_refresh;

/// User intents from the panel (D9).
pub(super) async fn handle_action(
    inner: &BtInner,
    action: Action,
    scan_conn: &tokio::sync::Mutex<Option<zbus::Connection>>,
) {
    match action {
        Action::Power { target } => {
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                    return;
                }
            };
            match set_powered(&conn, target).await {
                Ok(()) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.powered = target;
                    if !target {
                        snap.discovering = false;
                    }
                    snap.status.clear();
                }
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.status = format!("Power toggle failed: {e}");
                }
            }
            poll(inner).await;
        }
        Action::Scan => {
            let mut guard = scan_conn.lock().await;
            if guard.is_none() {
                match zbus::Connection::system().await {
                    Ok(conn) => *guard = Some(conn),
                    Err(e) => {
                        set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                        return;
                    }
                }
            }
            let Some(conn) = guard.as_ref() else {
                return;
            };
            let scanning = inner
                .snapshot
                .read()
                .map(|snap| snap.discovering)
                .unwrap_or(false);
            match toggle_scan(conn, scanning).await {
                Ok(discovering) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.discovering = discovering;
                    snap.status.clear();
                }
                Err(e) => {
                    *guard = None;
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.discovering = false;
                    snap.status = format!("Scan failed: {e}");
                }
            }
        }
        Action::Device { path } => {
            // The op is derived from the snapshot (the same lookup that
            // yields the name); `toggle_device` re-checks the live state
            // and reports the op it actually performed.
            let (name, op) = {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                match snap.devices.iter().find(|d| d.path == path) {
                    Some(d) => (d.name.clone(), DeviceOp::for_state(d.paired, d.connected)),
                    None => (String::new(), DeviceOp::Connect),
                }
            };
            {
                let Ok(mut snap) = inner.snapshot.write() else {
                    return;
                };
                snap.busy = true;
                snap.status = if name.is_empty() {
                    "Working…".to_string()
                } else {
                    format!("{} {name}…", op.progress())
                };
            }
            post_refresh("bluetooth");
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    finish_device(inner, name, op, Err(format!("D-Bus unavailable: {e}")));
                    return;
                }
            };
            let result = toggle_device(&conn, &path).await;
            finish_device(inner, name, op, result);
            poll(inner).await;
        }
        Action::Pin { path } => {
            let name = {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                snap.devices
                    .iter()
                    .find(|d| d.path == path)
                    .map(|d| d.name.clone())
                    .unwrap_or_default()
            };
            {
                let Ok(mut snap) = inner.snapshot.write() else {
                    return;
                };
                if snap.pinned.contains(&path) {
                    snap.pinned.remove(&path);
                    snap.status = format!("Unpinned {name}");
                } else {
                    snap.pinned.insert(path.clone());
                    snap.status = format!("Pinned {name}");
                }
            }
            post_refresh("bluetooth");
        }
        Action::Untrust { path } => {
            let name = {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                snap.devices
                    .iter()
                    .find(|d| d.path == path)
                    .map(|d| d.name.clone())
                    .unwrap_or_default()
            };
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.status = format!("Untrust failed: D-Bus unavailable: {e}");
                    return;
                }
            };
            let result = set_trusted(&conn, &path, false).await;
            let status = match result {
                Ok(()) => format!("Untrusted {name}"),
                Err(e) => format!("Untrust failed: {e}"),
            };
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            snap.status = status;
        }
        Action::Forget { path } => {
            let name = {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                snap.devices
                    .iter()
                    .find(|d| d.path == path)
                    .map(|d| d.name.clone())
                    .unwrap_or_default()
            };
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.status = format!("Forget failed: D-Bus unavailable: {e}");
                    return;
                }
            };
            let result = remove_device(&conn, &path).await;
            let status = match result {
                Ok(()) => format!("Forgot {name}"),
                Err(e) => format!("Forget failed: {e}"),
            };
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            snap.status = status;
            snap.devices.retain(|d| d.path != path);
            snap.pinned.remove(&path);
        }
    }
}

fn finish_device(inner: &BtInner, name: String, op: DeviceOp, result: Result<DeviceOp, String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = false;
    snap.status = match result {
        // The op BlueZ actually performed, not the one we predicted.
        Ok(done) => with_name(&name, done.done()),
        Err(e) => {
            if name.is_empty() {
                format!("{} failed: {e}", op.failure())
            } else {
                format!("{} {name} failed: {e}", op.failure())
            }
        }
    };
}

/// Phrase a status line, dropping the name when it is unknown.
fn with_name(name: &str, phrase: &str) -> String {
    if name.is_empty() {
        phrase.to_string()
    } else {
        format!("{phrase} {name}")
    }
}
