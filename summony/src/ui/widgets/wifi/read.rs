//! Reading NetworkManager state (D8): reads the current state (radio,
//! active connection, visible networks) over the session bus.

use super::dbus::{
    AccessPointProxy, ConnectionActiveProxy, ConnectionSettingsProxy, DeviceWirelessProxy,
    NetworkManagerProxy, nm_error,
};
use super::state::{NetworkInfo, WifiState, is_locked, ssid_to_string};

/// Read the current NetworkManager state (D8). Fails when NetworkManager
/// is not running (the widget degrades to an "unavailable" panel).
pub(super) async fn read_state(conn: &zbus::Connection) -> Result<WifiState, String> {
    let nm = NetworkManagerProxy::new(conn).await.map_err(nm_error)?;

    // zbus builds the proxy without checking the destination, so this
    // first real call is what tells us NetworkManager is on the bus;
    // failing it degrades the widget to the "unavailable" panel.
    let wireless_enabled = nm.wireless_enabled().await.map_err(nm_error)?;

    let mut current = None;
    if let Ok(active) = nm.get_active_connections().await {
        for path in active {
            let Ok(active_proxy) = ConnectionActiveProxy::builder(conn)
                .path(path.as_str())
                .build()
                .await
            else {
                continue;
            };
            let Ok(conn_path) = active_proxy.connection().await else {
                continue;
            };
            let Ok(conn_proxy) = ConnectionSettingsProxy::builder(conn)
                .path(conn_path.as_str())
                .build()
                .await
            else {
                continue;
            };
            if let Ok(id) = conn_proxy.id().await {
                current = Some(id);
                break;
            }
        }
    }

    let mut networks = Vec::new();
    if let Ok(devices) = nm.get_devices().await {
        for device in devices {
            let Ok(wireless) = DeviceWirelessProxy::builder(conn)
                .path(device.as_str())
                .build()
                .await
            else {
                continue; // not a Wi-Fi device
            };
            let Ok(aps) = wireless.access_points().await else {
                continue;
            };
            for ap_path in aps {
                let Ok(ap) = AccessPointProxy::builder(conn)
                    .path(ap_path.as_str())
                    .build()
                    .await
                else {
                    continue;
                };
                let (ssid, strength, flags) =
                    match (ap.ssid().await, ap.strength().await, ap.flags().await) {
                        (Ok(s), Ok(st), Ok(f)) => (s, st, f),
                        _ => continue,
                    };
                let ssid = ssid_to_string(&ssid);
                if ssid.is_empty() {
                    continue;
                }
                networks.push(NetworkInfo {
                    ssid,
                    strength,
                    locked: is_locked(flags),
                });
            }
            break; // the first Wi-Fi device is enough
        }
    }
    networks.sort_by(|a, b| {
        b.strength
            .cmp(&a.strength)
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    networks.dedup_by(|a, b| a.ssid == b.ssid);

    Ok(WifiState {
        wireless_enabled,
        current,
        networks,
    })
}
