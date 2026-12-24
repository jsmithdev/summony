//! Bluetooth widget (D9): BlueZ over system-bus D-Bus — adapter power,
//! paired-device list, scan toggle, and per-device connect/disconnect.
//! Degrades to an "unavailable" panel when BlueZ is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! BlueZ, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod adapter;
mod rows;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;
use zbus::wire::OwnedObjectPath;

use super::{TopBar, Widget, WidgetHost, post_refresh};
use adapter::DeviceInfo;

/// How often the widget re-reads BlueZ state.
const POLL: Duration = Duration::from_secs(2);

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
        power.add_css_class("bluetooth-power-toggle");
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
        let scroll_weak = scroll.downgrade();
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
                if snap.powered {
                    power.add_css_class("bluetooth-enabled");
                } else {
                    power.remove_css_class("bluetooth-enabled");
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
                        // Rebuilding wipes every row; remember the scroll
                        // offset so the list doesn't jump back to the top
                        // on each poll while a scan adds devices.
                        let saved = scroll_weak
                            .upgrade()
                            .map(|scroll| scroll.vadjustment().value());
                        rows::rebuild_rows(
                            &list,
                            &snap.devices,
                            &snap.pinned,
                            snap.available,
                            snap.powered,
                            snap.discovering,
                            inner.clone(),
                        );
                        if let (Some(saved), Some(scroll)) = (saved, scroll_weak.upgrade()) {
                            scroll.vadjustment().set_value(saved);
                        }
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
            // Shared across the action tasks so `Scan` keeps one
            // connection alive; the tokio mutex lets the guard live
            // across the awaits inside `handle_action`.
            let scan_conn = Arc::new(tokio::sync::Mutex::new(None));
            // Serializes action handling so two actions never interleave
            // while the poll loop below stays responsive.
            let action_lock = Arc::new(tokio::sync::Mutex::new(()));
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
                        // Handle the action on its own task: BlueZ calls
                        // like Connect can block for tens of seconds, and
                        // awaiting one here would stall the poll loop
                        // (frozen status, no updates until it returns).
                        let inner = inner.clone();
                        let scan_conn = scan_conn.clone();
                        let action_lock = action_lock.clone();
                        tokio::spawn(async move {
                            let _serial = action_lock.lock().await;
                            tokio::select! {
                                _ = inner.cancel.cancelled() => {}
                                () = actions::handle_action(&inner, action, &scan_conn) => {
                                    post_refresh(id);
                                }
                            }
                        });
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
    match adapter::read_state(&conn).await {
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
