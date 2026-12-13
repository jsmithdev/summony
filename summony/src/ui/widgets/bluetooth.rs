//! Bluetooth widget (D9): BlueZ over system-bus D-Bus — adapter power,
//! paired-device list, scan toggle, and per-device connect/disconnect.
//! Degrades to an "unavailable" panel when BlueZ is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! BlueZ, publishes a `Snapshot`, and posts `post_refresh`.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};
use zbus::wire::OwnedObjectPath;

use super::{TopBar, Widget, WidgetHost, post_refresh};

/// How often the widget re-reads BlueZ state.
const POLL: Duration = Duration::from_secs(2);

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
struct DeviceInfo {
    path: OwnedObjectPath,
    name: String,
    icon: String,
    paired: bool,
    connected: bool,
    trusted: bool,
}

/// A point-in-time view of the Bluetooth state (D9).
#[derive(Debug, Clone, PartialEq, Eq)]
struct BtState {
    pub powered: bool,
    pub discovering: bool,
    pub devices: Vec<DeviceInfo>,
}

/// UI-facing state: the last read BlueZ state plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    available: bool,
    powered: bool,
    discovering: bool,
    devices: Vec<DeviceInfo>,
    pinned: HashSet<OwnedObjectPath>,
    busy: bool,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    Power { target: bool },
    Scan,
    Device { path: OwnedObjectPath },
    Pin { path: OwnedObjectPath },
    Untrust { path: OwnedObjectPath },
    Forget { path: OwnedObjectPath },
}

pub struct BtWidget {
    inner: Arc<BtInner>,
    main_view: bool,
}

struct BtInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl BtWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(BtInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for BtWidget {
    fn id(&self) -> &'static str {
        "bluetooth"
    }

    fn title(&self) -> &str {
        "Bluetooth"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");
        content.add_css_class("bluetooth-content");

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let title = gtk4::Label::new(Some("Bluetooth"));
        title.add_css_class("bluetooth-title");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_visible(self.main_view);
        header.append(&title);
        let scan_btn = gtk4::Button::with_label("Scan");
        scan_btn.add_css_class("bluetooth-scan");
        header.append(&scan_btn);
        content.append(&header);

        // Power row: a switch whose state is driven by the snapshot
        // (the handler only forwards intent, avoiding a feedback loop).
        let power_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let power = gtk4::Switch::new();
        power_row.add_css_class("bluetooth-power");
        let power_icon = gtk4::Image::from_icon_name("bluetooth-symbolic");
        power_icon.add_css_class("bluetooth-icon");
        power_row.append(&power_icon);
        let power_labels = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        power_labels.set_hexpand(true);
        let power_label = gtk4::Label::new(Some("Bluetooth"));
        power_label.set_xalign(0.0);
        power_labels.append(&power_label);
        let state = gtk4::Label::builder().label("—").build();
        state.add_css_class("dim-label");
        state.add_css_class("bluetooth-detail");
        state.set_xalign(0.0);
        power_labels.append(&state);
        power_row.append(&power_labels);
        power_row.append(&power);
        content.append(&power_row);

        // Device list (rebuilt only when it actually changes).
        // `vexpand` lets the list fill the middle of the main Bluetooth view;
        // `max_content_height` only caps the *natural* request, so in the
        // sidebar (which allocates natural height) the list stays compact at
        // 160px while the main view grows it to fill and scrolls as needed.
        let list = gtk4::ListBox::new();
        list.add_css_class("bluetooth-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(160);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        // Status line.
        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        content.append(&status);

        let inner = self.inner.clone();
        let id = self.id();

        // Power: forward the intended state; the switch only flips when
        // the snapshot confirms it (D9).
        let inner_power = inner.clone();
        power.connect_state_set(move |_power, target| {
            let _ = inner_power.actions.send(Action::Power { target });
            glib::Propagation::Stop
        });

        // Scan: toggle discovery.
        let inner_scan = inner.clone();
        scan_btn.connect_clicked(move |_btn| {
            let _ = inner_scan.actions.send(Action::Scan);
        });

        let power_weak = power.downgrade();
        let state_weak = state.downgrade();
        let list_weak = list.downgrade();
        let scan_weak = scan_btn.downgrade();
        let status_weak = status.downgrade();
        // Last rendered rows, for change detection (main thread only).
        let last_rendered = std::cell::RefCell::new(
            None::<(Vec<DeviceInfo>, HashSet<OwnedObjectPath>, bool, bool, bool)>,
        );

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let Some(power) = power_weak.upgrade() else {
                    return;
                };
                power.set_sensitive(snap.available && !snap.busy);
                if power.state() != snap.powered {
                    power.set_active(snap.powered);
                }
                if let Some(state) = state_weak.upgrade() {
                    state.set_text(&match (snap.available, snap.powered) {
                        (true, true) => "Powered on".to_string(),
                        (true, false) => "Powered off".to_string(),
                        (false, _) => "Bluetooth unavailable".to_string(),
                    });
                }
                if let Some(list) = list_weak.upgrade() {
                    list.set_sensitive(!snap.busy);
                    let rendered = (
                        snap.devices.clone(),
                        snap.pinned.clone(),
                        snap.available,
                        snap.powered,
                        snap.discovering,
                    );
                    let changed = last_rendered.borrow().as_ref() != Some(&rendered);
                    if changed {
                        rebuild_rows(
                            &list,
                            &snap.devices,
                            &snap.pinned,
                            snap.available,
                            snap.powered,
                            snap.discovering,
                            inner.clone(),
                        );
                        *last_rendered.borrow_mut() = Some(rendered);
                    }
                }
                if let Some(scan) = scan_weak.upgrade() {
                    scan.set_sensitive(snap.available && snap.powered && !snap.busy);
                    scan.set_label(if snap.discovering {
                        "Stop scanning"
                    } else {
                        "Scan"
                    });
                }
                if let Some(status) = status_weak.upgrade() {
                    status.set_text(&snap.status);
                    status.set_visible(!snap.status.is_empty());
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
            let mut scan_conn = None;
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
                        handle_action(&inner, action, &mut scan_conn).await;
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

/// Re-read BlueZ and publish a fresh snapshot (D9).
async fn poll(inner: &BtInner) {
    let conn = match zbus::Connection::system().await {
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
            let was_available = snap.available;
            snap.available = true;
            snap.powered = state.powered;
            snap.discovering = snap.discovering && state.discovering && state.powered;
            snap.devices = state.devices.clone();
            if !was_available {
                snap.status.clear();
                info!(
                    powered = state.powered,
                    devices = state.devices.len(),
                    "bluetooth: BlueZ available"
                );
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

fn set_unavailable(inner: &BtInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = reason;
    snap.available = false;
    snap.powered = false;
    snap.discovering = false;
    snap.devices.clear();
}

/// User intents from the panel (D9).
async fn handle_action(inner: &BtInner, action: Action, scan_conn: &mut Option<zbus::Connection>) {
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
            if scan_conn.is_none() {
                match zbus::Connection::system().await {
                    Ok(conn) => *scan_conn = Some(conn),
                    Err(e) => {
                        set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                        return;
                    }
                }
            }
            let Some(conn) = scan_conn.as_ref() else {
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
                    *scan_conn = None;
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.discovering = false;
                    snap.status = format!("Scan failed: {e}");
                }
            }
        }
        Action::Device { path } => {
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
                snap.busy = true;
                snap.status = if name.is_empty() {
                    "Working…".to_string()
                } else {
                    format!("Updating {name}…")
                };
            }
            post_refresh("bluetooth");
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    finish_device(inner, name, Err(format!("D-Bus unavailable: {e}")));
                    return;
                }
            };
            let result = toggle_device(&conn, &path).await;
            finish_device(inner, name, result);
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
                    finish_device(inner, name, Err(format!("D-Bus unavailable: {e}")));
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
                    finish_device(inner, name, Err(format!("D-Bus unavailable: {e}")));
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

fn finish_device(inner: &BtInner, name: String, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = false;
    snap.status = match result {
        Ok(()) => format!("Updated {name}"),
        Err(e) => format!("Device update failed: {e}"),
    };
}

/// Read the current BlueZ state (D9). Fails when BlueZ is not running
/// (the widget degrades to an "unavailable" panel).
async fn read_state(conn: &zbus::Connection) -> Result<BtState, String> {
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
async fn set_powered(conn: &zbus::Connection, powered: bool) -> Result<(), String> {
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
async fn toggle_scan(conn: &zbus::Connection, scanning: bool) -> Result<bool, String> {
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

/// Connect a disconnected device, or disconnect a connected one (D9).
async fn toggle_device(conn: &zbus::Connection, path: &OwnedObjectPath) -> Result<(), String> {
    let dev = DeviceProxy::builder(conn)
        .path(path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let connected = dev.connected().await.unwrap_or(false);
    if !dev.paired().await.unwrap_or(false) {
        dev.pair().await.map_err(|e| e.to_string())
    } else if connected {
        dev.disconnect().await.map_err(|e| e.to_string())
    } else {
        dev.connect().await.map_err(|e| e.to_string())
    }
}

/// Trust or untrust a device (D9).
async fn remove_device(conn: &zbus::Connection, path: &OwnedObjectPath) -> Result<(), String> {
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

async fn set_trusted(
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

/// Connected first, then paired, then by name (D9).
fn sort_devices(devices: &mut [DeviceInfo], pinned: &HashSet<OwnedObjectPath>) {
    devices.sort_by(|a, b| {
        let a_pinned = pinned.contains(&a.path);
        let b_pinned = pinned.contains(&b.path);
        b_pinned
            .cmp(&a_pinned)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| b.connected.cmp(&a.connected))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Rebuild the device rows (main thread only).
fn rebuild_rows(
    list: &gtk4::ListBox,
    devices: &[DeviceInfo],
    pinned: &HashSet<OwnedObjectPath>,
    available: bool,
    powered: bool,
    discovering: bool,
    inner: Arc<BtInner>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    let mut devices = devices.to_vec();
    sort_devices(&mut devices, pinned);
    if devices.is_empty() {
        let empty = gtk4::Label::new(Some(if !available {
            "Bluetooth is unavailable"
        } else if !powered {
            "Turn on Bluetooth to see devices"
        } else if discovering {
            "Looking for devices…"
        } else {
            "No devices found"
        }));
        empty.add_css_class("dim-label");
        empty.add_css_class("bluetooth-empty");
        empty.set_wrap(true);
        list.append(&empty);
        return;
    }
    let mut group = None;
    for dev in devices {
        if group != Some(dev.paired) {
            group = Some(dev.paired);
            let heading = gtk4::Label::new(Some(if dev.paired { "Paired" } else { "Available" }));
            heading.add_css_class("bluetooth-section");
            heading.set_xalign(0.0);
            list.append(&heading);
        }
        let name = dev.name.clone();
        let path = dev.path.clone();
        let connected = dev.connected;
        let paired = dev.paired;
        let trusted = dev.trusted;
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(4)
            .build();
        row.add_css_class("flat");
        row.add_css_class("bluetooth-row");
        let device_button = gtk4::Button::builder().build();
        device_button.add_css_class("flat");
        device_button.add_css_class("bluetooth-device");
        device_button.set_hexpand(true);
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .build();
        let icon_name = if dev.icon.ends_with("-symbolic") {
            dev.icon.clone()
        } else {
            format!("{}-symbolic", dev.icon)
        };
        let icon = gtk4::Image::from_icon_name(&icon_name);
        icon.add_css_class("bluetooth-icon");
        if connected {
            icon.add_css_class("bluetooth-connected");
        }
        hbox.append(&icon);
        let labels = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        labels.set_hexpand(true);
        let label = gtk4::Label::new(Some(&name));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        labels.append(&label);
        let detail = gtk4::Label::new(Some(if connected {
            "Connected"
        } else if paired {
            "Paired"
        } else {
            "Available"
        }));
        detail.set_xalign(0.0);
        detail.add_css_class("dim-label");
        detail.add_css_class("bluetooth-detail");
        labels.append(&detail);
        hbox.append(&labels);
        device_button.set_child(Some(&hbox));

        let inner = inner.clone();
        let inner_device = inner.clone();
        device_button.connect_clicked(move |_row| {
            let _ = inner_device
                .actions
                .send(Action::Device { path: path.clone() });
        });
        row.append(&device_button);

        if paired {
            let is_pinned = pinned.contains(&dev.path);
            let pin_button = gtk4::Button::from_icon_name("view-pin-symbolic");
            pin_button.add_css_class("flat");
            pin_button.add_css_class("bluetooth-control");
            if is_pinned {
                pin_button.add_css_class("bluetooth-pinned");
            }
            pin_button.set_tooltip_text(if is_pinned {
                Some("Unpin device")
            } else {
                Some("Pin device")
            });

            let inner_pin = inner.clone();
            let pin_path = dev.path.clone();
            pin_button.connect_clicked(move |_| {
                let _ = inner_pin.actions.send(Action::Pin {
                    path: pin_path.clone(),
                });
            });
            row.append(&pin_button);

            let menu_button = gtk4::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .build();
            menu_button.add_css_class("flat");
            menu_button.add_css_class("bluetooth-control");
            let popover = gtk4::Popover::new();
            let menu = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(2)
                .build();

            if trusted {
                let untrust = gtk4::Button::with_label("Untrust");
                untrust.add_css_class("flat");
                untrust.add_css_class("bluetooth-menu-item");
                let inner_untrust = inner.clone();
                let untrust_path = dev.path.clone();
                untrust.connect_clicked(move |_| {
                    let _ = inner_untrust.actions.send(Action::Untrust {
                        path: untrust_path.clone(),
                    });
                });
                menu.append(&untrust);
            }

            let forget = gtk4::Button::with_label("Forget");
            forget.add_css_class("flat");
            forget.add_css_class("bluetooth-menu-item");
            let inner_forget = inner.clone();
            let forget_path = dev.path.clone();
            forget.connect_clicked(move |_| {
                let _ = inner_forget.actions.send(Action::Forget {
                    path: forget_path.clone(),
                });
            });
            menu.append(&forget);
            popover.set_child(Some(&menu));
            menu_button.set_popover(Some(&popover));
            row.append(&menu_button);
        }
        list.append(&row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(s: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(s).unwrap()
    }

    #[test]
    fn device_sorting() {
        let mut devices = vec![
            DeviceInfo {
                path: path("/a"),
                name: "Alpha".into(),
                icon: "bluetooth-symbolic".into(),
                paired: true,
                connected: false,
                trusted: false,
            },
            DeviceInfo {
                path: path("/b"),
                name: "Beta".into(),
                icon: "bluetooth-symbolic".into(),
                paired: false,
                connected: true,
                trusted: false,
            },
            DeviceInfo {
                path: path("/c"),
                name: "Gamma".into(),
                icon: "bluetooth-symbolic".into(),
                paired: true,
                connected: false,
                trusted: false,
            },
            DeviceInfo {
                path: path("/d"),
                name: "Delta".into(),
                icon: "bluetooth-symbolic".into(),
                paired: false,
                connected: false,
                trusted: false,
            },
        ];
        sort_devices(&mut devices, &HashSet::new());
        let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "Gamma", "Beta", "Delta"]);
    }

    /// End-to-end against a mock BlueZ on a private bus (D9).
    /// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
    /// `just test-bluetooth`, which starts `dbus-run-session` +
    /// `tests/mock_bluetooth.py`.
    #[tokio::test]
    async fn mock_bluetooth_end_to_end() {
        if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
            eprintln!("skipping mock_bluetooth_end_to_end: run `just test-bluetooth`");
            return;
        }
        let conn = zbus::Connection::session().await.expect("session bus");

        // 1. State: powered, paired devices, connected first.
        let state = read_state(&conn).await.expect("read_state");
        assert!(state.powered);
        assert!(!state.discovering);
        let names: Vec<&str> = state.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Headset", "Keyboard"]);
        assert!(state.devices[0].connected);
        assert!(state.devices[0].paired);
        assert!(state.devices[1].paired);
        assert!(!state.devices[1].connected);

        // 2. Power toggle round-trips; devices hidden when off.
        set_powered(&conn, false).await.expect("power off");
        let off = read_state(&conn).await.expect("read_state off");
        assert!(!off.powered);
        assert!(off.devices.is_empty());
        set_powered(&conn, true).await.expect("power on");
        assert!(read_state(&conn).await.unwrap().powered);

        // 3. Discovery exposes unpaired devices and belongs to each client.
        assert!(toggle_scan(&conn, false).await.expect("start scan"));
        let state = read_state(&conn).await.unwrap();
        assert!(state.discovering);
        let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
        assert!(!mouse.paired);
        let other_conn = zbus::Connection::session()
            .await
            .expect("second session bus");
        assert!(toggle_scan(&other_conn, false).await.expect("second scan"));
        assert!(!toggle_scan(&conn, true).await.expect("stop scan"));
        assert!(read_state(&conn).await.unwrap().discovering);
        assert!(
            !toggle_scan(&other_conn, true)
                .await
                .expect("stop second scan")
        );
        assert!(!read_state(&conn).await.unwrap().discovering);
        assert!(
            !read_state(&conn)
                .await
                .unwrap()
                .devices
                .iter()
                .any(|d| d.name == "Mouse")
        );

        // 4. Device connect/disconnect round-trips.
        let kb = read_state(&conn)
            .await
            .unwrap()
            .devices
            .into_iter()
            .find(|d| d.name == "Keyboard")
            .expect("keyboard");
        toggle_device(&conn, &kb.path)
            .await
            .expect("connect keyboard");
        let state = read_state(&conn).await.expect("read_state after connect");
        assert!(
            state
                .devices
                .iter()
                .find(|d| d.path == kb.path)
                .unwrap()
                .connected
        );
        toggle_device(&conn, &kb.path)
            .await
            .expect("disconnect keyboard");
        let state = read_state(&conn)
            .await
            .expect("read_state after disconnect");
        assert!(
            !state
                .devices
                .iter()
                .find(|d| d.path == kb.path)
                .unwrap()
                .connected
        );

        assert!(toggle_scan(&conn, false).await.expect("restart scan"));
        let state = read_state(&conn).await.unwrap();
        let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
        toggle_device(&conn, &mouse.path).await.expect("pair mouse");
        assert!(!toggle_scan(&conn, true).await.expect("stop scan"));
        let state = read_state(&conn).await.unwrap();
        let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
        assert!(mouse.paired);
        assert!(!mouse.connected);

        set_trusted(&conn, &mouse.path, true)
            .await
            .expect("trust mouse");
        let trusted = read_state(&conn)
            .await
            .unwrap()
            .devices
            .into_iter()
            .find(|d| d.path == mouse.path)
            .unwrap()
            .trusted;
        assert!(trusted);
        set_trusted(&conn, &mouse.path, false)
            .await
            .expect("untrust mouse");
        remove_device(&conn, &mouse.path)
            .await
            .expect("forget mouse");
        assert!(
            !read_state(&conn)
                .await
                .unwrap()
                .devices
                .iter()
                .any(|d| d.path == mouse.path)
        );
    }
}
