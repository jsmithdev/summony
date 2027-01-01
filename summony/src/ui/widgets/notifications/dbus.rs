//! D-Bus interfaces (D11a): the zbus proxy traits for dunst's private
//! command interface, mako, and the standard notification-daemon
//! interface, plus the well-known names and object paths.

// The zbus proxies below carry the D-Bus spec's parameter lists (e.g.
// `Notify` takes 9); the macro-generated proxy code can't take
// per-item allows, so scope the lint to this module.
#![allow(clippy::too_many_arguments)]

use std::collections::HashMap;

use zbus::wire::{OwnedVariant, Variant};

/// Well-known name of any notification daemon (D11a).
pub(super) const FDN_NAME: &str = "org.freedesktop.Notifications";
/// Object path of the notification daemon.
pub(super) const FDN_PATH: &str = "/org/freedesktop/Notifications";
/// dunst's private command interface (D11a).
pub(super) const DUNST_CMD0: &str = "org.dunstproject.cmd0";

/// dunst's private command interface (D11a): `Ping` is the new-API probe.
#[zbus::proxy(
    interface = "org.dunstproject.cmd0",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
pub(super) trait DunstCmd {
    fn ping(&self) -> zbus::Result<()>;
    fn notification_list_history(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
    fn notification_close_all(&self) -> zbus::Result<()>;
    fn notification_clear_history(&self) -> zbus::Result<()>;
}

/// mako's D-Bus interface (D11a). Mako exports this interface on
/// the owner of `org.freedesktop.Notifications`; unlike dunst it does
/// not acquire a separate well-known bus name.
#[zbus::proxy(
    interface = "fr.emersion.Mako",
    default_service = "org.freedesktop.Notifications",
    default_path = "/fr/emersion/Mako"
)]
pub(super) trait MakoCmd {
    fn list_notifications(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
    fn list_history(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
    fn dismiss_notifications(&self, args: HashMap<String, Variant<'_>>) -> zbus::Result<()>;
}

/// The standard notification-daemon interface (subset we use) (D11a).
#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
pub(super) trait Fdn {
    fn notify(
        &self,
        summary: String,
        replaces_id: u32,
        app_name: String,
        app_icon: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, Variant<'_>>,
        expires_timeout: i32,
    ) -> zbus::Result<u32>;
    fn get_server_information(&self) -> zbus::Result<(String, String, String, String)>;
}

/// A proxy for dunst's private command interface (D11a).
pub(super) async fn dunst_cmd(conn: &zbus::Connection) -> zbus::Result<DunstCmdProxy<'_>> {
    DunstCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}
