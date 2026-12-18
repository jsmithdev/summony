//! NetworkManager mutations (D8): radio toggle and connecting to a
//! network (create the connection profile, then activate it).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use zbus::wire::{OwnedObjectPath, OwnedVariant};

use super::dbus::{NetworkManagerProxy, NmSettingsProxy};
use super::state::ssid_to_string;

/// Toggle the wireless radio (D8).
pub(super) async fn set_radio(conn: &zbus::Connection, enabled: bool) -> Result<(), String> {
    let nm = NetworkManagerProxy::new(conn)
        .await
        .map_err(|e| e.to_string())?;
    nm.set_wireless_enabled(enabled)
        .await
        .map_err(|e| e.to_string())
}

/// Connect to a network: create the connection profile, then activate it
/// (D8). `psk` is `None` for open networks.
pub(super) async fn connect_network(
    conn: &zbus::Connection,
    ssid: &[u8],
    psk: Option<&str>,
) -> Result<(), String> {
    let any = root_path().ok_or("invalid root path")?;
    let settings = NmSettingsProxy::new(conn)
        .await
        .map_err(|e| e.to_string())?;
    let conn_path = settings
        .add_connection(connection_spec(ssid, psk), any)
        .await
        .map_err(|e| e.to_string())?;
    let nm = NetworkManagerProxy::new(conn)
        .await
        .map_err(|e| e.to_string())?;
    let any = root_path().ok_or("invalid root path")?;
    nm.activate_connection(conn_path, any.clone(), any)
        .await
        .map_err(|e| e.to_string())
}

fn root_path() -> Option<OwnedObjectPath> {
    OwnedObjectPath::try_from("/").ok()
}

/// Build the `a{sv}` spec for `AddConnection` (D8).
pub(super) fn connection_spec(ssid: &[u8], psk: Option<&str>) -> HashMap<String, OwnedVariant> {
    let mut connection: HashMap<String, String> = HashMap::new();
    connection.insert("id".into(), ssid_to_string(ssid));
    connection.insert("type".into(), "802-11-wireless".into());
    connection.insert("uuid".into(), new_uuid());

    let mut wifi: HashMap<String, Vec<u8>> = HashMap::new();
    wifi.insert("ssid".into(), ssid.to_vec());

    let mut security: HashMap<String, String> = HashMap::new();
    match psk {
        Some(psk) => {
            security.insert("key-mgmt".into(), "wpa-psk".into());
            security.insert("psk".into(), psk.to_string());
        }
        None => {
            security.insert("key-mgmt".into(), "none".into());
        }
    }

    let mut spec: HashMap<String, OwnedVariant> = HashMap::new();
    spec.insert("connection".into(), OwnedVariant::from(connection));
    spec.insert("wifi".into(), OwnedVariant::from(wifi));
    spec.insert("wifi-security".into(), OwnedVariant::from(security));
    spec
}

static UUID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A v4-shaped UUID without a `rand` dependency (D8): time nanos + a
/// counter, with the version/variant bits set.
pub(super) fn new_uuid() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let counter = UUID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&nanos.to_le_bytes());
    b[8..16].copy_from_slice(&counter.to_le_bytes());
    b[6] = (b[6] & 0x0f) | 0x40; // version 4
    b[8] = (b[8] & 0x3f) | 0x80; // variant 10
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}
