//! Notifications widget (D11b): observes the user's notification daemon
//! on the session bus — dunst via its private `org.dunstproject.cmd0`
//! interface, mako via `fr.emersion.Mako` (D11a). The top-bar bell shows
//! the displayed-notification count; the panel lists history with
//! dismiss/clear actions. Degrades to an "unavailable" panel when no
//! supported daemon is running.
//!
//! Neither daemon exposes a usable change signal for observation (dunst's
//! `NotificationClosed` is emitted to the originating client only, mako's
//! `Notifications` property emits invalidation only), so state is polled.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! the daemon, publishes a `Snapshot`, and posts `post_refresh`.

// The zbus proxies below carry the D-Bus spec's parameter lists (e.g.
// `Notify` takes 9); the macro-generated proxy code can't take
// per-item allows, so scope the lint to this module.
#![allow(clippy::too_many_arguments)]

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;
use zbus::wire::{ObjectPath, OwnedVariant, Variant};

use super::{TopBar, Widget, WidgetHost, post_refresh};

/// How often the widget re-reads the daemon's state.
const POLL: Duration = Duration::from_secs(2);

/// Max history entries shown in the panel.
const MAX_ROWS: usize = 20;

/// Well-known name of any notification daemon (D11a).
const FDN_NAME: &str = "org.freedesktop.Notifications";
/// Object path of the notification daemon.
const FDN_PATH: &str = "/org/freedesktop/Notifications";
/// dunst's private command interface (D11a).
const DUNST_CMD0: &str = "org.dunstproject.cmd0";
/// mako's well-known name (D11a).
const MAKO_NAME: &str = "fr.emersion.Mako";

/// dunst's private command interface (D11a): `Ping` is the new-API probe.
#[zbus::proxy(
    interface = "org.dunstproject.cmd0",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait DunstCmd {
    fn ping(&self) -> zbus::Result<()>;
    fn notification_list_history(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
    fn notification_close_all(&self) -> zbus::Result<()>;
    fn notification_clear_history(&self) -> zbus::Result<()>;
}

/// mako's D-Bus interface (D11a).
#[zbus::proxy(
    interface = "fr.emersion.Mako",
    default_service = "fr.emersion.Mako",
    default_path = "/fr/emersion/Mako"
)]
trait MakoCmd {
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
trait Fdn {
    fn notify(
        &self,
        summary: String,
        replaces_id: u32,
        app_name: ObjectPath<'_>,
        app_icon: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, Variant<'_>>,
        expires_timeout: i32,
    ) -> zbus::Result<u32>;
    fn get_server_information(&self) -> zbus::Result<(String, String, String, String)>;
}

/// One notification entry for the panel (D11b).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    summary: String,
    app: String,
    /// µs since the epoch (dunst only; mako has no timestamps).
    time_us: Option<i64>,
}

/// Which daemon we are observing (D11a).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Backend {
    /// No `org.freedesktop.Notifications` owner on the session bus.
    #[default]
    None,
    /// Some daemon owns the name, but it is not supported in v1.
    Unsupported {
        daemon: String,
    },
    Dunst {
        displayed: u32,
        entries: Vec<Entry>,
    },
    Mako {
        displayed: u32,
        entries: Vec<Entry>,
    },
}

impl Backend {
    fn supported(&self) -> bool {
        matches!(self, Self::Dunst { .. } | Self::Mako { .. })
    }

    fn is_dunst(&self) -> bool {
        matches!(self, Self::Dunst { .. })
    }

    fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unsupported { .. } => "unsupported",
            Self::Dunst { .. } => "dunst",
            Self::Mako { .. } => "mako",
        }
    }

    fn displayed(&self) -> u32 {
        match self {
            Self::Dunst { displayed, .. } | Self::Mako { displayed, .. } => *displayed,
            _ => 0,
        }
    }

    fn entries(&self) -> &[Entry] {
        match self {
            Self::Dunst { entries, .. } | Self::Mako { entries, .. } => entries,
            _ => &[],
        }
    }
}

/// UI-facing state: the last read daemon state plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    backend: Backend,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    DismissAll,
    ClearHistory,
}

pub struct NotifWidget {
    inner: Arc<NotifInner>,
}

struct NotifInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl NotifWidget {
    pub fn new() -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(NotifInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
        }
    }
}

impl Widget for NotifWidget {
    fn id(&self) -> &'static str {
        "notifications"
    }

    fn title(&self) -> &str {
        "Notifications"
    }

    fn build(&self, host: &mut WidgetHost, top_bar: &TopBar) -> gtk4::Widget {
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");

        // Status line (daemon name + counts, or the unavailable reason).
        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        content.append(&status);

        // History list (rebuilt only when it actually changes).
        let list = gtk4::ListBox::new();
        list.add_css_class("notif-list");
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(160);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        // Actions (dismiss works on any supported daemon; clearing the
        // history is dunst-only — mako has no such API, D11a).
        let actions_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let dismiss_btn = gtk4::Button::with_label("Dismiss all");
        dismiss_btn.add_css_class("notif-dismiss");
        let clear_btn = gtk4::Button::with_label("Clear history");
        clear_btn.add_css_class("notif-clear");
        clear_btn.set_visible(false);
        actions_box.append(&dismiss_btn);
        actions_box.append(&clear_btn);
        content.append(&actions_box);

        let inner = self.inner.clone();
        let id = self.id();

        let inner_dismiss = inner.clone();
        dismiss_btn.connect_clicked(move |_btn| {
            let _ = inner_dismiss.actions.send(Action::DismissAll);
        });
        let inner_clear = inner.clone();
        clear_btn.connect_clicked(move |_btn| {
            let _ = inner_clear.actions.send(Action::ClearHistory);
        });

        let list_weak = list.downgrade();
        let status_weak = status.downgrade();
        let dismiss_weak = dismiss_btn.downgrade();
        let clear_weak = clear_btn.downgrade();
        // The bell lives in the top bar (not this panel), so it is
        // captured directly; the closure is dropped on sidebar rebuild.
        let bell = top_bar.bell.clone();
        let bell_badge = top_bar.bell_badge.clone();
        // Last rendered rows, for change detection (main thread only).
        let last_rendered = std::cell::RefCell::new(Vec::<(String, String, String)>::new());

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let supported = snap.backend.supported();
                let displayed = snap.backend.displayed();
                let is_dunst = snap.backend.is_dunst();

                if let Some(status) = status_weak.upgrade() {
                    status.set_text(&status_text(&snap));
                }
                if let Some(list) = list_weak.upgrade() {
                    let rendered: Vec<(String, String, String)> = snap
                        .backend
                        .entries()
                        .iter()
                        .map(|e| {
                            (
                                e.summary.clone(),
                                e.app.clone(),
                                if is_dunst {
                                    format_us(e.time_us)
                                } else {
                                    String::new()
                                },
                            )
                        })
                        .collect();
                    if rendered != *last_rendered.borrow() {
                        rebuild_rows(&list, &rendered);
                        *last_rendered.borrow_mut() = rendered;
                    }
                }
                if let Some(dismiss) = dismiss_weak.upgrade() {
                    dismiss.set_sensitive(supported);
                }
                if let Some(clear) = clear_weak.upgrade() {
                    clear.set_visible(is_dunst);
                }
                // Bell + unread badge (D11b): the badge shows the number
                // of currently displayed notifications — an approximation
                // of "unread".
                bell.set_visible(supported);
                let badge_text = if displayed > 0 {
                    displayed.to_string()
                } else {
                    String::new()
                };
                bell_badge.set_text(&badge_text);
                bell_badge.set_visible(supported && displayed > 0);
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

/// Re-read the daemon's state and publish a fresh snapshot (D11b).
async fn poll(inner: &NotifInner) {
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    match read_state(&conn).await {
        Ok(backend) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            if snap.backend != backend {
                if !snap.backend.supported() && backend.supported() {
                    info!(daemon = backend.name(), "notifications: daemon available");
                }
                snap.backend = backend;
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

fn set_unavailable(inner: &NotifInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.backend = Backend::None;
}

/// User intents from the panel (D11b).
async fn handle_action(inner: &NotifInner, action: Action) {
    let backend = {
        let Ok(snap) = inner.snapshot.read() else {
            return;
        };
        snap.backend.clone()
    };
    if !backend.supported() {
        return;
    }
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    let (what, result) = match action {
        Action::DismissAll => ("Dismiss all", dismiss_all(&conn, &backend).await),
        Action::ClearHistory => ("Clear history", clear_history(&conn, &backend).await),
    };
    let ok = result.is_ok();
    finish_action(inner, what, result);
    // Re-read so the panel reflects the daemon's new state immediately.
    if ok && let Ok(backend) = read_state(&conn).await {
        let Ok(mut snap) = inner.snapshot.write() else {
            return;
        };
        snap.backend = backend;
    }
}

fn finish_action(inner: &NotifInner, what: &str, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = match result {
        Ok(()) => String::new(),
        Err(e) => format!("{what} failed: {e}"),
    };
}

/// Read the current notification-daemon state (D11a): detect the owner
/// of `org.freedesktop.Notifications`, identify it (dunst via the
/// `cmd0.Ping` probe, mako via its well-known name), and read its state.
async fn read_state(conn: &zbus::Connection) -> Result<Backend, String> {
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
    if names.iter().any(|n| n.as_str() == MAKO_NAME) {
        return mako_state(conn).await;
    }
    // Some other daemon owns the name (e.g. GNOME/KDE) — unsupported in v1.
    Ok(Backend::Unsupported {
        daemon: fdn_daemon_name(conn).await,
    })
}

/// A proxy for dunst's private command interface (D11a).
async fn dunst_cmd(conn: &zbus::Connection) -> zbus::Result<DunstCmdProxy<'_>> {
    DunstCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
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
            app: dict_str(d, "appname"),
            time_us: dict_i64(d, "timestamp"),
        })
        .collect();
    // dunst does not guarantee history order — sort newest first.
    entries.sort_by_key(|e| std::cmp::Reverse(e.time_us));
    entries.truncate(MAX_ROWS);
    Ok(Backend::Dunst { displayed, entries })
}

/// Read mako's displayed count + history (D11a): `ListHistory` is
/// already newest first, and its entries have no timestamps.
async fn mako_state(conn: &zbus::Connection) -> Result<Backend, String> {
    let mako = MakoCmdProxy::builder(conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let displayed = mako
        .list_notifications()
        .await
        .map_err(|e| e.to_string())?
        .len() as u32;
    let history = mako.list_history().await.map_err(|e| e.to_string())?;
    let entries: Vec<Entry> = history
        .iter()
        .take(MAX_ROWS)
        .map(|d| Entry {
            summary: dict_str(d, "summary"),
            app: dict_str(d, "app-name"),
            time_us: None,
        })
        .collect();
    Ok(Backend::Mako { displayed, entries })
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

/// Dismiss all currently displayed notifications (D11b).
async fn dismiss_all(conn: &zbus::Connection, backend: &Backend) -> Result<(), String> {
    match backend {
        Backend::Dunst { .. } => dunst_cmd(conn)
            .await
            .map_err(|e| e.to_string())?
            .notification_close_all()
            .await
            .map_err(|e| e.to_string()),
        Backend::Mako { .. } => {
            let mako = MakoCmdProxy::builder(conn)
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
                .map_err(|e| e.to_string())?;
            let mut args: HashMap<String, Variant<'_>> = HashMap::new();
            args.insert("all".to_string(), Variant::from(true));
            mako.dismiss_notifications(args)
                .await
                .map_err(|e| e.to_string())
        }
        _ => Err("no supported daemon".to_string()),
    }
}

/// Clear the daemon's history (D11b) — dunst-only; mako has no such API.
async fn clear_history(conn: &zbus::Connection, backend: &Backend) -> Result<(), String> {
    match backend {
        Backend::Dunst { .. } => dunst_cmd(conn)
            .await
            .map_err(|e| e.to_string())?
            .notification_clear_history()
            .await
            .map_err(|e| e.to_string()),
        _ => Err("this daemon does not support clearing history".to_string()),
    }
}

/// The panel's status line (D11b).
fn status_text(snap: &Snapshot) -> String {
    if !snap.status.is_empty() {
        return snap.status.clone();
    }
    match &snap.backend {
        Backend::None => "No notification daemon running".to_string(),
        Backend::Unsupported { daemon } => {
            format!("Daemon '{daemon}' not supported (v1: dunst, mako)")
        }
        backend => format!(
            "{} · {} displayed · {} in history",
            backend.name(),
            backend.displayed(),
            backend.entries().len()
        ),
    }
}

/// Read a string field from a daemon history entry (D11b).
fn dict_str(d: &HashMap<String, OwnedVariant>, key: &str) -> String {
    d.get(key)
        .and_then(|v| v.downcast_ref::<String>().ok())
        .unwrap_or_default()
}

/// Read a µs-since-epoch timestamp field from a dunst history entry (D11b).
fn dict_i64(d: &HashMap<String, OwnedVariant>, key: &str) -> Option<i64> {
    d.get(key).and_then(|v| v.downcast_ref::<i64>().ok())
}

/// Format a µs-since-epoch timestamp as `HH:MM` local (D11b).
fn format_us(time_us: Option<i64>) -> String {
    let Some(us) = time_us else {
        return String::new();
    };
    // Only HH:MM is shown, so truncating to whole seconds is fine.
    let Ok(dt) = glib::DateTime::from_unix_local(us.div_euclid(1_000_000)) else {
        return String::new();
    };
    dt.format("%H:%M")
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Rebuild the history rows (main thread only).
fn rebuild_rows(list: &gtk4::ListBox, rows: &[(String, String, String)]) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if rows.is_empty() {
        let empty = gtk4::Label::new(Some("No notifications"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for (summary, app, time) in rows {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(1)
            .build();
        row.add_css_class("notif-row");
        let summary_label = gtk4::Label::new(Some(summary));
        summary_label.set_hexpand(true);
        summary_label.set_xalign(0.0);
        summary_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.append(&summary_label);
        let mut meta = app.clone();
        if !time.is_empty() {
            meta = format!("{app} · {time}");
        }
        if !meta.is_empty() {
            let meta_label = gtk4::Label::new(Some(&meta));
            meta_label.add_css_class("dim-label");
            meta_label.set_xalign(0.0);
            meta_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row.append(&meta_label);
        }
        list.append(&row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variant<T: Into<Variant<'static>>>(v: T) -> OwnedVariant {
        OwnedVariant::try_from(v.into()).unwrap()
    }

    fn dunst_entry(
        summary: &str,
        app: &str,
        time_us: Option<i64>,
    ) -> HashMap<String, OwnedVariant> {
        let mut d: HashMap<String, OwnedVariant> = HashMap::new();
        d.insert("summary".into(), variant(summary.to_string()));
        d.insert("appname".into(), variant(app.to_string()));
        if let Some(t) = time_us {
            d.insert("timestamp".into(), variant(t));
        }
        d
    }

    #[test]
    fn dunst_entry_parsing() {
        let d = dunst_entry("Hello", "Mock App", Some(1_700_000_000_000_000));
        assert_eq!(dict_str(&d, "summary"), "Hello");
        assert_eq!(dict_str(&d, "appname"), "Mock App");
        assert_eq!(dict_i64(&d, "timestamp"), Some(1_700_000_000_000_000));
    }

    #[test]
    fn entry_missing_fields_default() {
        let d: HashMap<String, OwnedVariant> = HashMap::new();
        assert_eq!(dict_str(&d, "summary"), "");
        assert_eq!(dict_i64(&d, "timestamp"), None);
    }

    #[test]
    fn backend_helpers() {
        assert!(!Backend::None.supported());
        assert!(!Backend::Unsupported { daemon: "x".into() }.supported());
        let dunst = Backend::Dunst {
            displayed: 3,
            entries: vec![],
        };
        assert!(dunst.supported());
        assert!(dunst.is_dunst());
        assert_eq!(dunst.displayed(), 3);
        assert_eq!(dunst.name(), "dunst");
        let mako = Backend::Mako {
            displayed: 1,
            entries: vec![],
        };
        assert!(!mako.is_dunst());
        assert_eq!(mako.displayed(), 1);
        assert_eq!(Backend::None.displayed(), 0);
        assert!(Backend::None.entries().is_empty());
    }

    #[test]
    fn status_text_variants() {
        let mut snap = Snapshot::default();
        assert_eq!(status_text(&snap), "No notification daemon running");
        snap.backend = Backend::Unsupported {
            daemon: "gnome-shell".into(),
        };
        assert_eq!(
            status_text(&snap),
            "Daemon 'gnome-shell' not supported (v1: dunst, mako)"
        );
        snap.backend = Backend::Dunst {
            displayed: 2,
            entries: vec![Entry {
                summary: "a".into(),
                app: "b".into(),
                time_us: None,
            }],
        };
        assert_eq!(status_text(&snap), "dunst · 2 displayed · 1 in history");
        snap.status = "Dismiss all failed: x".into();
        assert_eq!(status_text(&snap), "Dismiss all failed: x");
    }

    #[test]
    fn format_us_shape() {
        let us = 1_700_000_000_000_000i64;
        let formatted = format_us(Some(us));
        assert_eq!(formatted.len(), 5, "got {formatted:?}");
        assert_eq!(formatted.as_bytes()[2], b':');
        let expected = glib::DateTime::from_unix_local(us.div_euclid(1_000_000))
            .unwrap()
            .format("%H:%M")
            .unwrap()
            .to_string();
        assert_eq!(formatted, expected);
        assert_eq!(format_us(None), "");
    }

    /// End-to-end against a mock dunst on a private bus (D11b).
    /// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
    /// `just test-notifications`, which starts `dbus-run-session` +
    /// `tests/mock_notifications.py`.
    #[tokio::test]
    async fn mock_dunst_end_to_end() {
        if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
            eprintln!("skipping mock_dunst_end_to_end: run `just test-notifications`");
            return;
        }
        let conn = zbus::Connection::session().await.expect("session bus");

        // 1. The mock is detected as dunst; history is newest first.
        let backend = read_state(&conn).await.expect("read_state");
        let Backend::Dunst { displayed, entries } = &backend else {
            panic!("expected dunst backend, got {backend:?}");
        };
        assert_eq!(*displayed, 2);
        let summaries: Vec<&str> = entries.iter().map(|e| e.summary.as_str()).collect();
        assert_eq!(
            summaries,
            vec!["History Two", "History One", "History Zero"]
        );
        assert_eq!(entries[0].app, "Mock App");
        assert!(entries[0].time_us.is_some());

        // 2. A new notification via the standard interface bumps the count.
        let fdn = FdnProxy::builder(&conn)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .expect("fdn proxy");
        let app = ObjectPath::try_from("/com/example/App").expect("object path");
        fdn.notify(
            "New Displayed".to_string(),
            0,
            app,
            String::new(),
            "body".to_string(),
            Vec::new(),
            HashMap::new(),
            -1,
        )
        .await
        .expect("notify");
        let backend = read_state(&conn).await.expect("read_state 2");
        assert_eq!(backend.displayed(), 3);

        // 3. Dismiss all moves the displayed notifications to the history.
        let backend = read_state(&conn).await.expect("read_state 3");
        dismiss_all(&conn, &backend).await.expect("dismiss_all");
        let backend = read_state(&conn).await.expect("read_state 4");
        assert_eq!(backend.displayed(), 0);
        assert_eq!(backend.entries().len(), 6);
        assert_eq!(backend.entries()[0].summary, "New Displayed");

        // 4. Clear history empties it.
        let backend = read_state(&conn).await.expect("read_state 5");
        clear_history(&conn, &backend).await.expect("clear_history");
        let backend = read_state(&conn).await.expect("read_state 6");
        assert!(backend.entries().is_empty());
    }
}
