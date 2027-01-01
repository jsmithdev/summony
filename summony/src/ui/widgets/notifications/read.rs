//! Reading notification-daemon state (D11a): detects which daemon
//! owns `org.freedesktop.Notifications` and reads its displayed count
//! and history.

use std::collections::HashMap;

use zbus::wire::OwnedVariant;

use super::dbus::{DUNST_CMD0, FDN_NAME, FDN_PATH, FdnProxy, MakoCmdProxy, dunst_cmd};
use super::state::{
    Backend, Entry, dict_i32, dict_i64, dict_str, dict_u8, dict_u32, urgency_from_byte,
    urgency_from_dunst_str,
};

/// Read the current notification-daemon state (D11a): detect the owner
/// of `org.freedesktop.Notifications`, identify it (dunst via the
/// `cmd0.Ping` probe, mako via its private interface), and read its state.
pub(super) async fn read_state(conn: &zbus::Connection) -> Result<Backend, String> {
    let dbus = zbus::fdo::DBusProxy::new(conn)
        .await
        .map_err(|e| format!("D-Bus unavailable: {e}"))?;
    let names = dbus.list_names().await.map_err(|e| e.to_string())?;
    if !names.iter().any(|n| n.as_str() == FDN_NAME) {
        return Ok(Backend::None);
    }
    // dunst: its private cmd0 interface answers Ping (D11a).
    if let Ok(cmd) = dunst_cmd(conn).await
        && cmd.ping().await.is_ok()
    {
        return dunst_state(conn).await;
    }
    if let Ok(mako) = MakoCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        && mako.list_notifications().await.is_ok()
    {
        return mako_state(conn).await;
    }
    // Some other daemon owns the name (e.g. GNOME/KDE) — unsupported in v1.
    Ok(Backend::Unsupported {
        daemon: fdn_daemon_name(conn).await,
    })
}

/// Read dunst's displayed count + history (D11a): the count comes from
/// the camelCase `displayedLength` property (which `#[zbus(property)]`
/// cannot map), the history from `NotificationListHistory` — displayed
/// notifications are not enumerable, only the history is.
async fn dunst_state(conn: &zbus::Connection) -> Result<Backend, String> {
    let props = zbus::fdo::PropertiesProxy::new(conn, FDN_NAME, FDN_PATH)
        .await
        .map_err(|e| e.to_string())?;
    let displayed = props
        .get(
            zbus::names::InterfaceName::from_static_str_unchecked(DUNST_CMD0),
            "displayedLength",
        )
        .await
        .map_err(|e| e.to_string())?;
    let displayed = u32::try_from(displayed).map_err(|e| e.to_string())?;
    let history = dunst_cmd(conn)
        .await
        .map_err(|e| e.to_string())?
        .notification_list_history()
        .await
        .map_err(|e| e.to_string())?;
    let mut entries: Vec<Entry> = history
        .iter()
        .map(|d| Entry {
            summary: dict_str(d, "summary"),
            body: dict_str(d, "body"),
            app: dict_str(d, "appname"),
            icon: dict_str(d, "icon_path"),
            id: dict_i32(d, "id").map(i64::from),
            time_us: dict_i64(d, "timestamp"),
            urgency: urgency_from_dunst_str(&dict_str(d, "urgency")),
        })
        .collect();
    // dunst does not guarantee history order — sort newest first. No
    // display cap here (D15): the history store ingests everything the
    // daemon reports; the panel caps its rows instead.
    entries.sort_by_key(|e| std::cmp::Reverse(e.time_us));
    Ok(Backend::Dunst { displayed, entries })
}

/// Read mako's displayed notifications + history (D11a, D16):
/// `ListHistory` is already newest first, and its entries have no
/// timestamps. Unlike dunst, mako lists its displayed notifications in
/// full, so they are parsed into entries (D16: per-app muting needs the
/// app name to filter the bell badge).
async fn mako_state(conn: &zbus::Connection) -> Result<Backend, String> {
    let mako = MakoCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let displayed: Vec<Entry> = mako
        .list_notifications()
        .await
        .map_err(|e| e.to_string())?
        .iter()
        .map(mako_entry)
        .collect();
    let history = mako.list_history().await.map_err(|e| e.to_string())?;
    let entries: Vec<Entry> = history.iter().map(mako_entry).collect();
    Ok(Backend::Mako { displayed, entries })
}

/// Decode one mako dict (D14, D16): `ListNotifications` and
/// `ListHistory` entries share mako's hyphenated keys.
fn mako_entry(d: &HashMap<String, OwnedVariant>) -> Entry {
    Entry {
        summary: dict_str(d, "summary"),
        body: dict_str(d, "body"),
        app: dict_str(d, "app-name"),
        icon: dict_str(d, "app-icon"),
        id: dict_u32(d, "id").map(i64::from),
        time_us: None,
        urgency: dict_u8(d, "urgency")
            .map(urgency_from_byte)
            .unwrap_or_default(),
    }
}

/// The name of the daemon owning `org.freedesktop.Notifications` (for
/// the unsupported panel) (D11a).
async fn fdn_daemon_name(conn: &zbus::Connection) -> String {
    let Ok(proxy) = FdnProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    else {
        return "unknown".to_string();
    };
    match proxy.get_server_information().await {
        Ok((name, ..)) if !name.is_empty() => name,
        _ => "unknown".to_string(),
    }
}
