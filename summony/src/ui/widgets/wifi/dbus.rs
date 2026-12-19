//! NetworkManager D-Bus interfaces (D8): the zbus proxy traits for the
//! NM main interface, wireless device, access point, active connection,
//! connection profile, and settings service.

use std::collections::HashMap;

use zbus::wire::{OwnedObjectPath, OwnedVariant};

/// NetworkManager's main interface (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
pub(super) trait NetworkManager {
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    fn set_wireless_enabled(&self, enabled: bool) -> zbus::Result<()>;
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn get_active_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn activate_connection(
        &self,
        connection: OwnedObjectPath,
        device: OwnedObjectPath,
        specific_object: OwnedObjectPath,
    ) -> zbus::Result<()>;
}

/// A wireless device (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Devices/0"
)]
pub(super) trait DeviceWireless {
    #[zbus(property)]
    fn access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

/// An access point (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/AccessPoints/0"
)]
pub(super) trait AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn flags(&self) -> zbus::Result<u32>;
}

/// An active connection (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/ActiveConnection/0"
)]
pub(super) trait ConnectionActive {
    #[zbus(property)]
    fn connection(&self) -> zbus::Result<OwnedObjectPath>;
}

/// A connection profile (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Connections/0"
)]
pub(super) trait ConnectionSettings {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
}

/// The NM settings service (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Settings"
)]
pub(super) trait NmSettings {
    fn add_connection(
        &self,
        spec: HashMap<String, OwnedVariant>,
        device: OwnedObjectPath,
    ) -> zbus::Result<OwnedObjectPath>;
}

/// A user-facing message for a failed NetworkManager call (D8): a
/// missing bus name means NetworkManager is not running.
pub(super) fn nm_error(e: zbus::Error) -> String {
    match &e {
        zbus::Error::FDO(fdo)
            if matches!(
                fdo.as_ref(),
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
            ) =>
        {
            "NetworkManager is not running".to_string()
        }
        _ => e.to_string(),
    }
}
