//! User-intent handling (D8): turns `Action`s from the panel into
//! NetworkManager mutations and snapshot updates on the background task.

use super::connect::{connect_network, set_radio};
use super::state::ssid_to_string;
use super::task::{poll, set_unavailable};
use super::{Action, Backend, WifiInner};

/// User intents from the panel (D8).
pub(super) async fn handle_action(inner: &WifiInner, action: Action) {
    match action {
        Action::ToggleRadio { target } => {
            let backend = inner.snapshot.read().ok().and_then(|snap| snap.backend);
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                    return;
                }
            };
            let result = match backend {
                Some(Backend::NetworkManager) => set_radio(&conn, target).await,
                Some(Backend::Iwd) => super::iwd::set_radio(&conn, target).await,
                None => Err("Wi-Fi unavailable".to_string()),
            };
            match result {
                Ok(()) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.wireless_enabled = target;
                }
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.status = format!("Radio toggle failed: {e}");
                }
            }
            // Re-sync: if NetworkManager vanished, the widget degrades to
            // "unavailable" instead of keeping a live radio.
            poll(inner).await;
        }
        Action::Connect { ssid, psk } => {
            let name = ssid_to_string(&ssid);
            let backend = inner.snapshot.read().ok().and_then(|snap| snap.backend);
            {
                let Ok(mut snap) = inner.snapshot.write() else {
                    return;
                };
                snap.busy = true;
                snap.status = format!("Connecting to {name}…");
            }
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    finish_connect(inner, name, Err(format!("D-Bus unavailable: {e}")));
                    return;
                }
            };
            let result = match backend {
                Some(Backend::NetworkManager) => {
                    connect_network(&conn, &ssid, psk.as_deref()).await
                }
                Some(Backend::Iwd) => {
                    super::iwd::connect_network(&conn, &name, psk.as_deref()).await
                }
                None => Err("Wi-Fi unavailable".to_string()),
            };
            finish_connect(inner, name, result);
            poll(inner).await;
        }
    }
}

fn finish_connect(inner: &WifiInner, name: String, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = false;
    snap.selected = None;
    snap.status = match result {
        Ok(()) => format!("Connected to {name}"),
        Err(e) => format!("Connection failed: {e}"),
    };
}
