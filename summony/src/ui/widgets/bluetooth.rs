//! Bluetooth widget (D9): BlueZ over system-bus D-Bus — adapter power,
//! paired-device list, scan toggle, and per-device connect/disconnect.
//! Degrades to an "unavailable" panel when BlueZ is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! BlueZ, publishes a `Snapshot`, and posts `post_refresh`.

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
    fn paired(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn connected(&self) -> zbus::Result<bool>;
    fn connect(&self) -> zbus::Result<()>;
    fn disconnect(&self) -> zbus::Result<()>;
}

/// One visible device (D9).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DeviceInfo {
    path: OwnedObjectPath,
    name: String,
    paired: bool,
    connected: bool,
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
    busy: bool,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    Power { target: bool },
    Scan,
    Device { path: OwnedObjectPath },
}

pub struct BtWidget {
    inner: Arc<BtInner>,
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
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(BtInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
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

        // Power row: a switch whose state is driven by the snapshot
        // (the handler only forwards intent, avoiding a feedback loop).
        let power_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let power = gtk4::Switch::new();
        let power_label = gtk4::Label::new(Some("Bluetooth"));
        power_row.append(&power);
        power_row.append(&power_label);
        content.append(&power_row);

        // State line (Powered on / Powered off / unavailable).
        let state = gtk4::Label::builder().label("—").build();
        state.set_xalign(0.0);
        content.append(&state);

        // Device list (rebuilt only when it actually changes).
        // `vexpand` lets the list fill the middle of the main Bluetooth view;
        // `max_content_height` only caps the *natural* request, so in the
        // sidebar (which allocates natural height) the list stays compact at
        // 160px while the main view grows it to fill and scrolls as needed.
        let list = gtk4::ListBox::new();
        list.add_css_class("bluetooth-list");
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(160);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        // Scan button (sensitive only while available and powered).
        let scan_btn = gtk4::Button::with_label("Scan");
        scan_btn.add_css_class("bluetooth-scan");
        content.append(&scan_btn);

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
        let last_rendered =
            std::cell::RefCell::new(Vec::<(OwnedObjectPath, String, bool, bool)>::new());

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let Some(power) = power_weak.upgrade() else {
                    return;
                };
                power.set_sensitive(snap.available);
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
                    let changed = rows_changed(&last_rendered.borrow(), &snap.devices);
                    if changed {
                        rebuild_rows(&list, &snap.devices, inner.clone());
                        *last_rendered.borrow_mut() = snap
                            .devices
                            .iter()
                            .map(|d| (d.path.clone(), d.name.clone(), d.paired, d.connected))
                            .collect();
                    }
                }
                if let Some(scan) = scan_weak.upgrade() {
                    scan.set_sensitive(snap.available && snap.powered);
                    scan.set_label(if snap.discovering {
                        "Stop scan"
                    } else {
                        "Scan"
                    });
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
            snap.discovering = state.discovering;
            snap.devices = state.devices.clone();
            if !was_available {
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
    if snap.available && snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.available = false;
    snap.powered = false;
    snap.discovering = false;
    snap.devices.clear();
}

/// User intents from the panel (D9).
async fn handle_action(inner: &BtInner, action: Action) {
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
                }
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.status = format!("Power toggle failed: {e}");
                }
            }
        }
        Action::Scan => {
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    set_unavailable(inner, format!("D-Bus unavailable: {e}"));
                    return;
                }
            };
            match toggle_scan(&conn).await {
                Ok(discovering) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
                    snap.discovering = discovering;
                    snap.status = if discovering {
                        "Scanning…".to_string()
                    } else {
                        "Scan stopped".to_string()
                    };
                }
                Err(e) => {
                    let Ok(mut snap) = inner.snapshot.write() else {
                        return;
                    };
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
            let conn = match zbus::Connection::system().await {
                Ok(conn) => conn,
                Err(e) => {
                    finish_device(inner, path, name, Err(format!("D-Bus unavailable: {e}")));
                    return;
                }
            };
            let result = toggle_device(&conn, &path).await;
            finish_device(inner, path, name, result);
        }
    }
}

fn finish_device(inner: &BtInner, path: OwnedObjectPath, name: String, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = false;
    snap.status = match result {
        Ok(()) => {
            // Optimistically flip the connection state; the next poll
            // confirms it against BlueZ.
            if let Some(dev) = snap.devices.iter_mut().find(|d| d.path == path) {
                dev.connected = !dev.connected;
            }
            format!("Updated {name}")
        }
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
            let name = alias.or(name).filter(|n| !n.is_empty()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let paired = dev.paired().await.unwrap_or(false);
            let connected = dev.connected().await.unwrap_or(false);
            devices.push(DeviceInfo {
                path,
                name,
                paired,
                connected,
            });
        }
    }
    sort_devices(&mut devices);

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
async fn toggle_scan(conn: &zbus::Connection) -> Result<bool, String> {
    let (adapter_path, _) = managed(conn).await?;
    let adapter = AdapterProxy::builder(conn)
        .path(adapter_path.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let discovering = adapter.discovering().await.unwrap_or(false);
    if discovering {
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
    if connected {
        dev.disconnect().await.map_err(|e| e.to_string())
    } else {
        dev.connect().await.map_err(|e| e.to_string())
    }
}

/// Connected first, then paired, then by name (D9).
fn sort_devices(devices: &mut [DeviceInfo]) {
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Rebuild the device rows (main thread only).
fn rebuild_rows(list: &gtk4::ListBox, devices: &[DeviceInfo], inner: Arc<BtInner>) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if devices.is_empty() {
        let empty = gtk4::Label::new(Some("No devices"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for dev in devices {
        let name = dev.name.clone();
        let path = dev.path.clone();
        let connected = dev.connected;
        let paired = dev.paired;
        let row = gtk4::Button::builder().build();
        row.add_css_class("flat");
        row.add_css_class("bluetooth-row");
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let label = gtk4::Label::new(Some(&name));
        label.set_hexpand(true);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let tag = gtk4::Label::new(Some(if connected {
            "Connected"
        } else if paired {
            "Paired"
        } else {
            ""
        }));
        tag.add_css_class("dim-label");
        hbox.append(&label);
        hbox.append(&tag);
        row.set_child(Some(&hbox));

        let inner = inner.clone();
        row.connect_clicked(move |_row| {
            let _ = inner.actions.send(Action::Device { path: path.clone() });
        });
        list.append(&row);
    }
}

/// Whether the rendered rows differ from the new state (D9).
fn rows_changed(last: &[(OwnedObjectPath, String, bool, bool)], now: &[DeviceInfo]) -> bool {
    if last.len() != now.len() {
        return true;
    }
    last.iter()
        .zip(now)
        .any(|((lp, ln, lpaired, lconnected), d)| {
            lp != &d.path || ln != &d.name || lpaired != &d.paired || lconnected != &d.connected
        })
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
                paired: true,
                connected: false,
            },
            DeviceInfo {
                path: path("/b"),
                name: "Beta".into(),
                paired: false,
                connected: true,
            },
            DeviceInfo {
                path: path("/c"),
                name: "Gamma".into(),
                paired: true,
                connected: false,
            },
            DeviceInfo {
                path: path("/d"),
                name: "Delta".into(),
                paired: false,
                connected: false,
            },
        ];
        sort_devices(&mut devices);
        let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Beta", "Alpha", "Gamma", "Delta"]);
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

        // 1. State: powered, three devices, connected first.
        let state = read_state(&conn).await.expect("read_state");
        assert!(state.powered);
        assert!(!state.discovering);
        let names: Vec<&str> = state.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["Headset", "Keyboard", "Mouse"]);
        assert!(state.devices[0].connected);
        assert!(state.devices[0].paired);
        assert!(state.devices[1].paired);
        assert!(!state.devices[1].connected);
        assert!(!state.devices[2].paired);
        assert!(!state.devices[2].connected);

        // 2. Power toggle round-trips; devices hidden when off.
        set_powered(&conn, false).await.expect("power off");
        let off = read_state(&conn).await.expect("read_state off");
        assert!(!off.powered);
        assert!(off.devices.is_empty());
        set_powered(&conn, true).await.expect("power on");
        assert!(read_state(&conn).await.unwrap().powered);

        // 3. Scan toggle round-trips.
        assert!(toggle_scan(&conn).await.expect("start scan"));
        assert!(read_state(&conn).await.unwrap().discovering);
        assert!(!toggle_scan(&conn).await.expect("stop scan"));
        assert!(!read_state(&conn).await.unwrap().discovering);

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
    }
}
