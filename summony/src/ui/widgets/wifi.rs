//! Wi-Fi widget (D8): NetworkManager over session-bus D-Bus — radio
//! on/off, network list (signal strength, locked), current connection,
//! and connect with an inline password prompt. Degrades to an
//! "unavailable" panel when NetworkManager is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! NetworkManager, publishes a `Snapshot`, and posts `post_refresh`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use zbus::wire::{OwnedObjectPath, OwnedVariant};

use super::{TopBar, Widget, WidgetHost, post_refresh};

/// How often the widget re-reads NetworkManager state.
const POLL: Duration = Duration::from_secs(2);

/// NM AccessPoint flag bits meaning the network requires authentication.
const AP_PRIVACY_BITS: u32 = 0x1 | 0x2 | 0x4; // PRIVACY_WEP | PRIVACY_WPA | PRIVACY_RSN

/// NetworkManager's main interface (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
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
trait DeviceWireless {
    #[zbus(property)]
    fn access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

/// An access point (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/AccessPoints/0"
)]
trait AccessPoint {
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
trait ConnectionActive {
    #[zbus(property)]
    fn connection(&self) -> zbus::Result<OwnedObjectPath>;
}

/// A connection profile (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Connections/0"
)]
trait ConnectionSettings {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
}

/// The NM settings service (subset we use).
#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Settings"
)]
trait NmSettings {
    fn add_connection(
        &self,
        spec: HashMap<String, OwnedVariant>,
        device: OwnedObjectPath,
    ) -> zbus::Result<OwnedObjectPath>;
}

/// One visible network (D8).
#[derive(Debug, Clone, PartialEq, Eq)]
struct NetworkInfo {
    ssid: String,
    strength: u8,
    locked: bool,
}

/// A point-in-time view of the Wi-Fi state (D8).
#[derive(Debug, Clone, PartialEq, Eq)]
struct WifiState {
    pub wireless_enabled: bool,
    pub current: Option<String>,
    pub networks: Vec<NetworkInfo>,
}

/// UI-facing state: the last read NetworkManager state plus the
/// widget's own bookkeeping. The background task writes it, the panel
/// refresh closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    available: bool,
    wireless_enabled: bool,
    current: Option<String>,
    networks: Vec<NetworkInfo>,
    /// SSID awaiting a password (the inline prompt is shown for it).
    selected: Option<String>,
    busy: bool,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    ToggleRadio { target: bool },
    Connect { ssid: Vec<u8>, psk: Option<String> },
}

pub struct WifiWidget {
    inner: Arc<WifiInner>,
    main_view: bool,
}

struct WifiInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl WifiWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(WifiInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for WifiWidget {
    fn id(&self) -> &'static str {
        "wifi"
    }

    fn title(&self) -> &str {
        "Wi-Fi"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");
        content.add_css_class("wifi-content");

        // Title (main view only; the sidebar expander provides its own).
        let title = gtk4::Label::new(Some("Wi-Fi"));
        title.add_css_class("wifi-title");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_visible(self.main_view);
        content.append(&title);

        // Radio row: a switch whose state is driven by the snapshot
        // (the handler only forwards intent, avoiding a feedback loop).
        let radio_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let radio = gtk4::Switch::new();
        let radio_label = gtk4::Label::new(Some("Wi-Fi"));
        radio_row.append(&radio);
        radio_row.append(&radio_label);
        content.append(&radio_row);

        // Current connection.
        let current = gtk4::Label::builder().label("—").build();
        current.set_xalign(0.0);
        content.append(&current);

        // Network list (rebuilt only when it actually changes).
        let list = gtk4::ListBox::new();
        list.add_css_class("wifi-list");
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(160);
        // `vexpand` lets the list fill the main Wi-Fi view; `max_content_height`
        // only caps the natural request, so the sidebar stays compact at 160px.
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        // Inline password prompt (shown for a locked network).
        let pass_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(4)
            .build();
        let pass_entry = gtk4::Entry::new();
        pass_entry.set_visibility(false);
        pass_entry.set_placeholder_text(Some("Password (empty = open)"));
        pass_entry.set_hexpand(true);
        let connect_btn = gtk4::Button::with_label("Connect");
        pass_row.append(&pass_entry);
        pass_row.append(&connect_btn);
        pass_row.set_visible(false);
        content.append(&pass_row);

        // Status line.
        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        content.append(&status);

        let inner = self.inner.clone();
        let id = self.id();

        // Radio: forward the intended state; the switch only flips when
        // the snapshot confirms it (D8).
        let inner_radio = inner.clone();
        radio.connect_state_set(move |_radio, target| {
            let _ = inner_radio.actions.send(Action::ToggleRadio { target });
            glib::Propagation::Stop
        });

        // Connect button / Enter in the password entry.
        let inner_btn = inner.clone();
        let entry_weak = pass_entry.downgrade();
        connect_btn.connect_clicked(move |_btn| {
            submit_connect(&inner_btn, entry_weak.upgrade().as_ref());
        });
        let inner_entry = inner.clone();
        pass_entry.connect_activate(move |entry| {
            submit_connect(&inner_entry, Some(entry));
        });

        let radio_weak = radio.downgrade();
        let current_weak = current.downgrade();
        let list_weak = list.downgrade();
        let pass_row_weak = pass_row.downgrade();
        let status_weak = status.downgrade();
        // Last rendered rows, for change detection (main thread only).
        let last_rendered = std::cell::RefCell::new(Vec::<(String, u8, bool)>::new());

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let Some(radio) = radio_weak.upgrade() else {
                    return;
                };
                radio.set_sensitive(snap.available);
                if radio.state() != snap.wireless_enabled {
                    radio.set_active(snap.wireless_enabled);
                }
                if let Some(current) = current_weak.upgrade() {
                    current.set_text(&match (&snap.current, snap.available) {
                        (Some(name), true) => format!("Connected: {name}"),
                        (None, true) => "Not connected".to_string(),
                        (_, false) => "Wi-Fi unavailable".to_string(),
                    });
                }
                if let Some(list) = list_weak.upgrade() {
                    let changed = rows_changed(&last_rendered.borrow(), &snap.networks);
                    if changed {
                        rebuild_rows(&list, &snap.networks, inner.clone(), pass_row_weak.clone());
                        *last_rendered.borrow_mut() = snap
                            .networks
                            .iter()
                            .map(|n| (n.ssid.clone(), n.strength, n.locked))
                            .collect();
                    }
                }
                if let Some(pass_row) = pass_row_weak.upgrade() {
                    pass_row.set_visible(snap.selected.is_some() && snap.available);
                }
                if let Some(status) = status_weak.upgrade() {
                    status.set_text(&snap.status);
                }
            }),
        );
        content.upcast()
    }

    fn start(&self, runtime: tokio::runtime::Handle) {
        let inner = self.inner.clone();
        let id = self.id();
        runtime.spawn(async move {
            let Some(mut rx) = inner.actions_rx.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            let mut interval = tokio::time::interval(POLL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = inner.cancel.cancelled() => break,
                    _ = interval.tick() => {
                        poll(&inner).await;
                        post_refresh(id);
                    }
                    maybe_action = rx.recv() => {
                        let Some(action) = maybe_action else {
                            break;
                        };
                        handle_action(&inner, action).await;
                        post_refresh(id);
                    }
                }
            }
        });
    }

    fn stop(&self) {
        self.inner.cancel.cancel();
    }
}

/// Re-read NetworkManager and publish a fresh snapshot (D8).
async fn poll(inner: &WifiInner) {
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    match read_state(&conn).await {
        Ok(state) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            snap.available = true;
            snap.wireless_enabled = state.wireless_enabled;
            snap.current = state.current;
            snap.networks = state.networks;
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

fn set_unavailable(inner: &WifiInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.available && snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.available = false;
    snap.networks.clear();
    snap.current = None;
}

/// User intents from the panel (D8).
async fn handle_action(inner: &WifiInner, action: Action) {
    match action {
        Action::ToggleRadio { target } => {
            let conn = match zbus::Connection::session().await {
                Ok(conn) => conn,
                Err(e) => {
                    set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                    return;
                }
            };
            match set_radio(&conn, target).await {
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
        }
        Action::Connect { ssid, psk } => {
            let name = ssid_to_string(&ssid);
            {
                let Ok(mut snap) = inner.snapshot.write() else {
                    return;
                };
                snap.busy = true;
                snap.status = format!("Connecting to {name}…");
            }
            let conn = match zbus::Connection::session().await {
                Ok(conn) => conn,
                Err(e) => {
                    finish_connect(inner, name, Err(format!("D-Bus unavailable: {e}")));
                    return;
                }
            };
            let result = connect_network(&conn, &ssid, psk.as_deref()).await;
            finish_connect(inner, name, result);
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

/// Read the current NetworkManager state (D8). Fails when NetworkManager
/// is not running (the widget degrades to an "unavailable" panel).
async fn read_state(conn: &zbus::Connection) -> Result<WifiState, String> {
    let nm = NetworkManagerProxy::new(conn)
        .await
        .map_err(|e| format!("NetworkManager is not running: {e}"))?;

    let wireless_enabled = match nm.wireless_enabled().await {
        Ok(v) => v,
        Err(e) => {
            debug!("wifi: reading WirelessEnabled failed: {e}");
            false
        }
    };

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

/// Toggle the wireless radio (D8).
async fn set_radio(conn: &zbus::Connection, enabled: bool) -> Result<(), String> {
    let nm = NetworkManagerProxy::new(conn)
        .await
        .map_err(|e| e.to_string())?;
    nm.set_wireless_enabled(enabled)
        .await
        .map_err(|e| e.to_string())
}

/// Connect to a network: create the connection profile, then activate it
/// (D8). `psk` is `None` for open networks.
async fn connect_network(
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

/// NM AccessPoint SSIDs are UTF-8, sometimes with a trailing NUL.
fn ssid_to_string(bytes: &[u8]) -> String {
    let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    String::from_utf8_lossy(trimmed).into_owned()
}

/// Whether an access point requires authentication (D8).
fn is_locked(flags: u32) -> bool {
    flags & AP_PRIVACY_BITS != 0
}

/// Build the `a{sv}` spec for `AddConnection` (D8).
fn connection_spec(ssid: &[u8], psk: Option<&str>) -> HashMap<String, OwnedVariant> {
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
fn new_uuid() -> String {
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

/// Submit the pending connection (D8): the selected SSID plus the
/// password entry's text (empty = open network).
fn submit_connect(inner: &WifiInner, entry: Option<&gtk4::Entry>) {
    let Ok(snap) = inner.snapshot.read() else {
        return;
    };
    let Some(selected) = snap.selected.clone() else {
        return;
    };
    let psk = entry.map(|e| e.text().to_string()).unwrap_or_default();
    let _ = inner.actions.send(Action::Connect {
        ssid: selected.into_bytes(),
        psk: if psk.is_empty() { None } else { Some(psk) },
    });
}

/// Rebuild the network rows (main thread only).
fn rebuild_rows(
    list: &gtk4::ListBox,
    networks: &[NetworkInfo],
    inner: Arc<WifiInner>,
    pass_row: glib::WeakRef<gtk4::Box>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if networks.is_empty() {
        let empty = gtk4::Label::new(Some("No networks"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for net in networks {
        let ssid = net.ssid.clone();
        let locked = net.locked;
        let row = gtk4::Button::builder().build();
        row.add_css_class("flat");
        row.add_css_class("wifi-row");
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let name = gtk4::Label::new(Some(&ssid));
        name.set_hexpand(true);
        name.set_xalign(0.0);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let strength = gtk4::Label::new(Some(&format!("{}%", net.strength)));
        strength.add_css_class("dim-label");
        let lock = gtk4::Label::new(Some(if locked { "🔒" } else { "" }));
        hbox.append(&name);
        hbox.append(&strength);
        hbox.append(&lock);
        row.set_child(Some(&hbox));

        let inner = inner.clone();
        let pass_row = pass_row.clone();
        row.connect_clicked(move |_row| {
            if locked {
                // Show the inline password prompt for this network.
                if let Ok(mut snap) = inner.snapshot.write() {
                    snap.selected = Some(ssid.clone());
                }
                if let Some(pass_row) = pass_row.upgrade() {
                    pass_row.set_visible(true);
                }
            } else {
                let _ = inner.actions.send(Action::Connect {
                    ssid: ssid.clone().into_bytes(),
                    psk: None,
                });
            }
        });
        list.append(&row);
    }
}

/// Whether the rendered rows differ from the new state (strength is
/// bucketed so ±1 % jitter does not cause churn).
fn rows_changed(last: &[(String, u8, bool)], now: &[NetworkInfo]) -> bool {
    if last.len() != now.len() {
        return true;
    }
    last.iter()
        .zip(now)
        .any(|((ls, lst, ll), n)| ls != &n.ssid || *ll != n.locked || lst / 10 != n.strength / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssid_decoding() {
        assert_eq!(ssid_to_string(b"Hello\0"), "Hello");
        assert_eq!(ssid_to_string(b"Hello"), "Hello");
        assert_eq!(ssid_to_string(b"caf\xc3\xa9\0"), "café");
        assert_eq!(ssid_to_string(b""), "");
    }

    #[test]
    fn locked_detection() {
        assert!(!is_locked(0));
        assert!(is_locked(0x1)); // PRIVACY_WEP
        assert!(is_locked(0x2)); // PRIVACY_WPA
        assert!(is_locked(0x4)); // PRIVACY_RSN
        assert!(is_locked(0x7));
        assert!(!is_locked(0x8)); // AUTH only
    }

    #[test]
    fn uuid_shape() {
        let a = new_uuid();
        let b = new_uuid();
        assert_eq!(a.len(), 36);
        assert_ne!(a, b);
        let bytes = a.as_bytes();
        assert_eq!(bytes[8], b'-');
        assert_eq!(bytes[13], b'-');
        assert_eq!(bytes[18], b'-');
        assert_eq!(bytes[23], b'-');
        assert_eq!(bytes[14], b'4'); // version
        assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b')); // variant
    }

    #[test]
    fn connection_spec_open() {
        let spec = connection_spec(b"OpenNet", None);
        assert_eq!(spec.len(), 3);
        let connection: HashMap<String, String> = spec["connection"].clone().try_into().unwrap();
        assert_eq!(connection["id"], "OpenNet");
        assert_eq!(connection["type"], "802-11-wireless");
        assert_eq!(connection["uuid"].len(), 36);
        let wifi: HashMap<String, Vec<u8>> = spec["wifi"].clone().try_into().unwrap();
        assert_eq!(wifi["ssid"], b"OpenNet");
        let security: HashMap<String, String> = spec["wifi-security"].clone().try_into().unwrap();
        assert_eq!(security["key-mgmt"], "none");
        assert!(!security.contains_key("psk"));
    }

    #[test]
    fn connection_spec_psk() {
        let spec = connection_spec(b"net-5G", Some("s3cret"));
        let security: HashMap<String, String> = spec["wifi-security"].clone().try_into().unwrap();
        assert_eq!(security["key-mgmt"], "wpa-psk");
        assert_eq!(security["psk"], "s3cret");
    }

    #[test]
    fn rows_changed_detection() {
        let now = vec![NetworkInfo {
            ssid: "A".into(),
            strength: 80,
            locked: true,
        }];
        let same = vec![(
            "A".to_string(),
            81, // within the 10% bucket
            true,
        )];
        assert!(!rows_changed(&same, &now));
        let different_strength = vec![("A".to_string(), 40, true)];
        assert!(rows_changed(&different_strength, &now));
        let different_ssid = vec![("B".to_string(), 80, true)];
        assert!(rows_changed(&different_ssid, &now));
        let different_lock = vec![("A".to_string(), 80, false)];
        assert!(rows_changed(&different_lock, &now));
        assert!(rows_changed(&[], &now));
    }

    /// End-to-end against a mock NetworkManager on a private bus (D8).
    /// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via `just test-wifi`,
    /// which starts `dbus-run-session` + `tests/mock_nm.py`.
    #[tokio::test]
    async fn mock_nm_end_to_end() {
        if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
            eprintln!("skipping mock_nm_end_to_end: run `just test-wifi`");
            return;
        }
        let conn = zbus::Connection::session().await.expect("session bus");

        // 1. State: three networks, strongest first, correct lock flags.
        let state = read_state(&conn).await.expect("read_state");
        assert!(state.wireless_enabled);
        assert_eq!(state.current.as_deref(), Some("MockNet-5G"));
        let ssids: Vec<&str> = state.networks.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(ssids, vec!["MockNet-5G", "CafeOpen", "OldWpa"]);
        assert_eq!(state.networks[0].strength, 92);
        assert!(state.networks[0].locked);
        assert!(!state.networks[1].locked);
        assert!(state.networks[2].locked);

        // 2. Radio toggle round-trips.
        set_radio(&conn, false).await.expect("set_radio off");
        assert!(!read_state(&conn).await.unwrap().wireless_enabled);
        set_radio(&conn, true).await.expect("set_radio on");
        assert!(read_state(&conn).await.unwrap().wireless_enabled);

        // 3. Connecting to the open network activates it.
        connect_network(&conn, b"CafeOpen", None)
            .await
            .expect("connect open");
        let state = read_state(&conn).await.expect("read_state after connect");
        assert_eq!(state.current.as_deref(), Some("CafeOpen"));

        // 4. Connecting to a locked network with a PSK activates it.
        connect_network(&conn, b"OldWpa", Some("hunter2"))
            .await
            .expect("connect psk");
        let state = read_state(&conn)
            .await
            .expect("read_state after psk connect");
        assert_eq!(state.current.as_deref(), Some("OldWpa"));
    }
}
