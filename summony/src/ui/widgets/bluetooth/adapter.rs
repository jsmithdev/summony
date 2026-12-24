//! BlueZ D-Bus layer (D9): the `org.bluez` adapter/device proxies, the
//! point-in-time state read, and the per-action mutations.

use tracing::debug;
use zbus::wire::OwnedObjectPath;

/// A BlueZ adapter (subset we use).
#[zbus::proxy(
    interface = "org.bluez.Adapter1",
    default_service = "org.bluez",
    default_path = "/org/bluez/hci0"
)]
trait Adapter {
    #[zbus(property)]
    fn powered(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_powered(&self, powered: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn discovering(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn alias(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
    fn start_discovery(&self) -> zbus::Result<()>;
    fn stop_discovery(&self) -> zbus::Result<()>;
    fn remove_device(&self, device: OwnedObjectPath) -> zbus::Result<()>;
}

/// A BlueZ device (subset we use).
#[zbus::proxy(
    interface = "org.bluez.Device1",
    default_service = "org.bluez",
    default_path = "/org/bluez/hci0/dev_00_00_00_00_00_00"
)]
trait Device {
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn alias(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn address(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn icon(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn paired(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn connected(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn trusted(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_trusted(&self, trusted: bool) -> zbus::Result<()>;
    fn pair(&self) -> zbus::Result<()>;
    fn connect(&self) -> zbus::Result<()>;
    fn disconnect(&self) -> zbus::Result<()>;
}

/// One visible device (D9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeviceInfo {
    pub(super) path: OwnedObjectPath,
    pub(super) name: String,
    pub(super) icon: String,
    pub(super) paired: bool,
    pub(super) connected: bool,
    pub(super) trusted: bool,
}

/// The connection operation a device toggle performs (D9), derived from
/// the device's paired/connected state so the status line can name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeviceOp {
    Pair,
    Connect,
    Disconnect,
}

impl DeviceOp {
    /// The operation a toggle performs for a device in this state.
    pub(super) fn for_state(paired: bool, connected: bool) -> Self {
        if !paired {
            DeviceOp::Pair
        } else if connected {
            DeviceOp::Disconnect
        } else {
            DeviceOp::Connect
        }
    }
    /// In-progress phrasing, e.g. "Connecting {name}…".
    pub(super) fn progress(&self) -> &'static str {
        match self {
            DeviceOp::Pair => "Pairing",
            DeviceOp::Connect => "Connecting",
            DeviceOp::Disconnect => "Disconnecting",
        }
    }
    /// Completed phrasing, e.g. "Connected {name}".
    pub(super) fn done(&self) -> &'static str {
        match self {
            DeviceOp::Pair => "Paired",
            DeviceOp::Connect => "Connected",
            DeviceOp::Disconnect => "Disconnected",
        }
    }
    /// Failure phrasing, e.g. "Connect {name} failed: {e}".
    pub(super) fn failure(&self) -> &'static str {
        match self {
            DeviceOp::Pair => "Pair",
            DeviceOp::Connect => "Connect",
            DeviceOp::Disconnect => "Disconnect",
        }
    }
}

/// A point-in-time view of the Bluetooth state (D9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BtState {
    pub powered: bool,
    pub discovering: bool,
    pub devices: Vec<DeviceInfo>,
}

/// Read the current BlueZ state (D9). Fails when BlueZ is not running
/// (the widget degrades to an "unavailable" panel).
pub(super) async fn read_state(conn: &zbus::Connection) -> Result<BtState, String> {
    let (adapter_path, device_paths) = managed(conn).await?;
    let adapter = AdapterProxy::builder(conn)
        .path(adapter_path.as_str())
        .build()
        .await
        .map_err(|e| format!("BlueZ adapter unavailable: {e}"))?;

    let powered = match adapter.powered().await {
        Ok(v) => v,
        Err(e) => {
            debug!("bluetooth: reading Powered failed: {e}");
            false
        }
    };
    let discovering = adapter.discovering().await.unwrap_or(false);

    let mut devices = Vec::new();
    if powered {
        for path in device_paths {
            let Ok(dev) = DeviceProxy::builder(conn).path(path.as_str()).build().await else {
                continue;
            };
            let alias = dev.alias().await.ok();
            let name = dev.name().await.ok();
            let address = dev.address().await.ok();
            let name = alias
                .filter(|name| !name.is_empty())
                .or_else(|| name.filter(|name| !name.is_empty()))
                .or_else(|| address.filter(|address| !address.is_empty()))
                .unwrap_or_else(|| "Unknown device".to_string());
            let icon = dev
                .icon()
                .await
                .unwrap_or_else(|_| "bluetooth-symbolic".to_string());
            let paired = dev.paired().await.unwrap_or(false);
            let connected = dev.connected().await.unwrap_or(false);
            let trusted = dev.trusted().await.unwrap_or(false);
            devices.push(DeviceInfo {
                path,
                name,
                icon,
                paired,
                connected,
                trusted,
            });
        }
    }

    Ok(BtState {
        powered,
        discovering,
        devices,
    })
}

/// Enumerate BlueZ objects via the ObjectManager at `/` (D9): the first
/// adapter path and every device path.
async fn managed(
    conn: &zbus::Connection,
) -> Result<(OwnedObjectPath, Vec<OwnedObjectPath>), String> {
    let om = zbus::fdo::ObjectManagerProxy::builder(conn)
        .destination("org.bluez")
        .path("/")
        .build()
        .await
        .map_err(|e| format!("BlueZ is not running: {e}"))?;
    let objects = om.get_managed_objects().await.map_err(|e| e.to_string())?;
    let mut adapter = None;
    let mut device_paths = Vec::new();
    for (path, ifaces) in &objects {
        for iface in ifaces.keys() {
            match iface.as_str() {
                "org.bluez.Adapter1" if adapter.is_none() => adapter = Some(path.clone()),
                "org.bluez.Device1" => device_paths.push(path.clone()),
                _ => {}
            }
        }
    }
    let adapter = adapter.ok_or("no BlueZ adapter found".to_string())?;
    Ok((adapter, device_paths))
}

/// Toggle the adapter power (D9).
pub(super) async fn set_powered(conn: &zbus::Connection, powered: bool) -> Result<(), String> {
    let (adapter_path, _) = managed(conn).await?;
    let adapter = AdapterProxy::builder(conn)
        .path(adapter_path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    adapter
        .set_powered(powered)
        .await
        .map_err(|e| e.to_string())
}

/// Toggle discovery; returns the new discovering state (D9).
pub(super) async fn toggle_scan(conn: &zbus::Connection, scanning: bool) -> Result<bool, String> {
    let (adapter_path, _) = managed(conn).await?;
    let adapter = AdapterProxy::builder(conn)
        .path(adapter_path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    if scanning {
        adapter.stop_discovery().await.map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        adapter.start_discovery().await.map_err(|e| e.to_string())?;
        Ok(true)
    }
}

/// Connect a disconnected device, or disconnect a connected one (D9);
/// returns the operation performed so the caller can phrase the result.
pub(super) async fn toggle_device(
    conn: &zbus::Connection,
    path: &OwnedObjectPath,
) -> Result<DeviceOp, String> {
    let dev = DeviceProxy::builder(conn)
        .path(path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let connected = dev.connected().await.unwrap_or(false);
    let op = if !dev.paired().await.unwrap_or(false) {
        dev.pair().await.map_err(|e| e.to_string())?;
        DeviceOp::Pair
    } else if connected {
        dev.disconnect().await.map_err(|e| e.to_string())?;
        DeviceOp::Disconnect
    } else {
        dev.connect().await.map_err(|e| e.to_string())?;
        DeviceOp::Connect
    };
    Ok(op)
}

/// Trust or untrust a device (D9).
pub(super) async fn remove_device(
    conn: &zbus::Connection,
    path: &OwnedObjectPath,
) -> Result<(), String> {
    let (adapter_path, _) = managed(conn).await?;
    let adapter = AdapterProxy::builder(conn)
        .path(adapter_path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    adapter
        .remove_device(path.clone())
        .await
        .map_err(|e| e.to_string())
}

pub(super) async fn set_trusted(
    conn: &zbus::Connection,
    path: &OwnedObjectPath,
    trusted: bool,
) -> Result<(), String> {
    let dev = DeviceProxy::builder(conn)
        .path(path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    if trusted {
        dev.set_trusted(true).await.map_err(|e| e.to_string())
    } else {
        dev.set_trusted(false).await.map_err(|e| e.to_string())
    }
}
