//! Media widget (D10): MPRIS over session-bus D-Bus — player list,
//! current track + artist + art, and play/pause/next/prev controls.
//! Degrades to a "no players" panel when no MPRIS players are present.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! MPRIS players, publishes a `Snapshot`, and posts `post_refresh`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};
use zbus::wire::OwnedVariant;

use super::{TopBar, Widget, WidgetHost, post_refresh};

/// How often the widget re-reads MPRIS state.
const POLL: Duration = Duration::from_secs(2);

/// Bus-name prefix of all MPRIS players.
const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";

/// MPRIS root object (subset we use).
#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait MprisRoot {
    #[zbus(property)]
    fn identity(&self) -> zbus::Result<String>;
}

/// MPRIS player object (subset we use).
#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait MprisPlayer {
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;
    #[zbus(property)]
    fn can_play(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_pause(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_next(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_previous(&self) -> zbus::Result<bool>;
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
}

/// One visible MPRIS player (D10).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlayerInfo {
    bus_name: String,
    identity: String,
    status: String,
    title: String,
    artist: String,
    /// Local art path (only `file://` URLs are loaded in v1).
    art: Option<String>,
    can_play: bool,
    can_pause: bool,
    can_go_next: bool,
    can_go_previous: bool,
}

/// UI-facing state: the last read player list plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    available: bool,
    players: Vec<PlayerInfo>,
    selected: Option<String>,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    Select { bus_name: String },
    PlayPause,
    Next,
    Previous,
}

pub struct MediaWidget {
    inner: Arc<MediaInner>,
    main_view: bool,
}

struct MediaInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl MediaWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(MediaInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }

    fn build_main(&self, host: &mut WidgetHost) -> gtk4::Widget {
        // Rich media view implementation.
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .build();
        content.add_css_class("widget-content");
        content.add_css_class("media-main");

        let header = gtk4::Label::builder().label("Media").build();
        header.add_css_class("media-main-title");
        header.set_xalign(0.0);
        content.append(&header);

        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(24)
            .build();
        body.set_vexpand(true);
        body.set_valign(gtk4::Align::Center);

        let art = gtk4::Image::new();
        art.set_pixel_size(220);
        art.add_css_class("media-main-art");
        art.set_icon_size(gtk4::IconSize::Large);
        art.set_icon_name(Some("audio-x-generic-symbolic"));
        art.set_valign(gtk4::Align::Center);
        body.append(&art);

        let details = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .build();
        details.set_hexpand(true);
        details.set_valign(gtk4::Align::Center);

        let source_row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .build();
        let listening = gtk4::Label::builder().label("Listening from").build();
        listening.add_css_class("dim-label");
        let source = gtk4::Label::builder().label("—").build();
        source.add_css_class("media-main-source");
        source.set_hexpand(true);
        source.set_xalign(0.0);
        source.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        source_row.append(&listening);
        source_row.append(&source);
        details.append(&source_row);

        let title = gtk4::Label::builder().label("No media players").build();
        title.add_css_class("media-main-track");
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.set_max_width_chars(26);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let artist = gtk4::Label::builder().label("").build();
        artist.add_css_class("media-main-artist");
        artist.set_xalign(0.0);
        artist.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        details.append(&title);
        details.append(&artist);

        let controls = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        controls.set_halign(gtk4::Align::Center);
        controls.set_margin_top(10);
        let prev = gtk4::Button::builder().icon_name("media-seek-backward-symbolic").build();
        let play = gtk4::Button::builder().icon_name("media-playback-start-symbolic").build();
        let next = gtk4::Button::builder().icon_name("media-seek-forward-symbolic").build();
        for (button, css) in [(&prev, "media-main-prev"), (&play, "media-main-play"), (&next, "media-main-next")] {
            button.add_css_class("media-main-control");
            button.add_css_class(css);
        }
        controls.append(&prev);
        controls.append(&play);
        controls.append(&next);
        details.append(&controls);

        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        details.append(&status);
        body.append(&details);
        content.append(&body);

        let list = gtk4::ListBox::new();
        list.add_css_class("media-main-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(70);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        let inner = self.inner.clone();
        let id = self.id();
        let inner_play = inner.clone();
        play.connect_clicked(move |_button| { let _ = inner_play.actions.send(Action::PlayPause); });
        let inner_next = inner.clone();
        next.connect_clicked(move |_button| { let _ = inner_next.actions.send(Action::Next); });
        let inner_prev = inner.clone();
        prev.connect_clicked(move |_button| { let _ = inner_prev.actions.send(Action::Previous); });

        let art_weak = art.downgrade();
        let source_weak = source.downgrade();
        let title_weak = title.downgrade();
        let artist_weak = artist.downgrade();
        let prev_weak = prev.downgrade();
        let play_weak = play.downgrade();
        let next_weak = next.downgrade();
        let status_weak = status.downgrade();
        let _list_weak = list.downgrade();
        let _last_rendered = std::cell::RefCell::new(Vec::<(String, String, String, String, String)>::new());
        let last_art = std::cell::RefCell::new(None::<String>);

        host.register(id, Box::new(move || {
            let Ok(snap) = inner.snapshot.read() else { return; };
            let selected = snap.selected.as_deref()
                .and_then(|sel| snap.players.iter().find(|p| p.bus_name == sel));

            if let Some(source) = source_weak.upgrade() {
                source.set_text(selected.map(|p| p.identity.as_str()).unwrap_or("—"));
            }
            if let Some(title) = title_weak.upgrade() {
                title.set_text(match selected {
                    Some(p) if !p.title.is_empty() => p.title.as_str(),
                    Some(_) => "Untitled track",
                    None if snap.players.is_empty() => "No media players",
                    None => "Select a player",
                });
            }
            if let Some(artist) = artist_weak.upgrade() {
                artist.set_text(selected.map(|p| p.artist.as_str()).unwrap_or_default());
            }

            if let Some(art) = art_weak.upgrade() {
                let art_path = selected.and_then(|p| p.art.clone()).filter(|p| Path::new(p).exists());
                if last_art.borrow().as_ref() != art_path.as_ref() {
                    *last_art.borrow_mut() = art_path.clone();
                    if let Some(path) = art_path.as_deref() { art.set_from_file(Some(path)); }
                    else { art.set_icon_name(Some("audio-x-generic-symbolic")); }
                }
            }

            let (can_prev, can_play, can_next, playing) = match selected {
                Some(p) => (p.can_go_previous, p.can_play || p.can_pause, p.can_go_next, p.status == "Playing"),
                None => (false, false, false, false),
            };
            if let Some(prev) = prev_weak.upgrade() { prev.set_sensitive(can_prev); }
            if let Some(play) = play_weak.upgrade() {
                play.set_sensitive(can_play);
                play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
            }
            if let Some(next) = next_weak.upgrade() { next.set_sensitive(can_next); }
            if let Some(status) = status_weak.upgrade() { status.set_text(&snap.status); }
        }));
        content.upcast()
    }
}

impl Widget for MediaWidget {
    fn id(&self) -> &'static str {
        "media"
    }

    fn title(&self) -> &str {
        "Media"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        if self.main_view {
            return self.build_main(host);
        }

        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");

        let list = gtk4::ListBox::new();
        list.add_css_class("media-list");
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(120);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        let track_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .build();
        let art = gtk4::Image::new();
        art.set_pixel_size(48);
        let track_text = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .build();
        let title = gtk4::Label::builder().label("").build();
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let artist = gtk4::Label::builder().label("").build();
        artist.add_css_class("dim-label");
        artist.set_xalign(0.0);
        artist.set_hexpand(true);
        artist.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        track_text.append(&title);
        track_text.append(&artist);
        track_box.append(&art);
        track_box.append(&track_text);
        content.append(&track_box);

        let controls = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let prev_btn = gtk4::Button::with_label("Prev");
        let pp_btn = gtk4::Button::with_label("Play");
        let next_btn = gtk4::Button::with_label("Next");
        prev_btn.add_css_class("media-prev");
        pp_btn.add_css_class("media-play");
        next_btn.add_css_class("media-next");
        controls.append(&prev_btn);
        controls.append(&pp_btn);
        controls.append(&next_btn);
        content.append(&controls);

        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        content.append(&status);

        let inner = self.inner.clone();
        let id = self.id();
        let inner_pp = inner.clone();
        pp_btn.connect_clicked(move |_btn| { let _ = inner_pp.actions.send(Action::PlayPause); });
        let inner_next = inner.clone();
        next_btn.connect_clicked(move |_btn| { let _ = inner_next.actions.send(Action::Next); });
        let inner_prev = inner.clone();
        prev_btn.connect_clicked(move |_btn| { let _ = inner_prev.actions.send(Action::Previous); });

        let list_weak = list.downgrade();
        let title_weak = title.downgrade();
        let artist_weak = artist.downgrade();
        let art_weak = art.downgrade();
        let prev_weak = prev_btn.downgrade();
        let pp_weak = pp_btn.downgrade();
        let next_weak = next_btn.downgrade();
        let status_weak = status.downgrade();
        let last_rendered = std::cell::RefCell::new(Vec::<(String, String, String, String, String)>::new());
        let last_art = std::cell::RefCell::new(None::<String>);

        host.register(id, Box::new(move || {
            let Ok(snap) = inner.snapshot.read() else { return; };
            let selected = snap.selected.as_deref()
                .and_then(|sel| snap.players.iter().find(|p| p.bus_name == sel));

            if let Some(list) = list_weak.upgrade() {
                let changed = rows_changed(&last_rendered.borrow(), &snap.players);
                if changed {
                    rebuild_rows(&list, &snap.players, snap.selected.as_deref(), inner.clone());
                    *last_rendered.borrow_mut() = snap.players.iter().map(|p| (
                        p.bus_name.clone(), p.identity.clone(), p.status.clone(), p.title.clone(), p.artist.clone(),
                    )).collect();
                }
            }

            let (track_title, track_artist) = match selected {
                Some(p) => (p.title.clone(), p.artist.clone()),
                None if snap.players.is_empty() => ("No media players".to_string(), String::new()),
                None => ("Select a player".to_string(), String::new()),
            };
            if let Some(title) = title_weak.upgrade() { title.set_text(&track_title); }
            if let Some(artist) = artist_weak.upgrade() { artist.set_text(&track_artist); }

            if let Some(art_img) = art_weak.upgrade() {
                let art_path = selected.and_then(|p| p.art.clone()).filter(|p| Path::new(p).exists());
                if last_art.borrow().as_ref() != art_path.as_ref() {
                    *last_art.borrow_mut() = art_path.clone();
                    art_img.set_from_file(art_path.as_deref());
                }
            }

            let (can_prev, can_pp, can_next, playing) = match selected {
                Some(p) => (p.can_go_previous, p.can_play || p.can_pause, p.can_go_next, p.status == "Playing"),
                None => (false, false, false, false),
            };
            if let Some(prev) = prev_weak.upgrade() { prev.set_sensitive(can_prev); }
            if let Some(pp) = pp_weak.upgrade() {
                pp.set_sensitive(can_pp);
                pp.set_label(if playing { "Pause" } else { "Play" });
            }
            if let Some(next) = next_weak.upgrade() { next.set_sensitive(can_next); }
            if let Some(status) = status_weak.upgrade() { status.set_text(&snap.status); }
        }));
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

/// Re-read MPRIS and publish a fresh snapshot (D10).
async fn poll(inner: &MediaInner) {
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    match read_state(&conn).await {
        Ok(players) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            let was_available = snap.available;
            snap.available = true;
            // Keep the current selection while that player still exists;
            // otherwise (re-)select the first player.
            let still_there = snap
                .selected
                .as_deref()
                .is_some_and(|sel| players.iter().any(|p| p.bus_name == sel));
            if !still_there {
                snap.selected = players.first().map(|p| p.bus_name.clone());
            }
            snap.players = players;
            if !was_available {
                info!(
                    players = snap.players.len(),
                    "media: MPRIS players available"
                );
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

fn set_unavailable(inner: &MediaInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    if snap.available && snap.status.is_empty() {
        // Only surface the reason once; keep it stable across polls.
        snap.status = reason;
    }
    snap.available = false;
    snap.players.clear();
    snap.selected = None;
}

/// User intents from the panel (D10).
async fn handle_action(inner: &MediaInner, action: Action) {
    if let Action::Select { bus_name } = action {
        let Ok(mut snap) = inner.snapshot.write() else {
            return;
        };
        snap.selected = Some(bus_name);
        snap.status.clear();
        return;
    }
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    let Some(bus_name) = selected_name(inner) else {
        return;
    };
    let (what, result) = match action {
        Action::PlayPause => ("Play/pause", play_pause(&conn, &bus_name).await),
        Action::Next => ("Next", next_track(&conn, &bus_name).await),
        Action::Previous => ("Previous", prev_track(&conn, &bus_name).await),
        Action::Select { .. } => return,
    };
    finish_action(inner, what, result);
}

fn finish_action(inner: &MediaInner, what: &str, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = match result {
        Ok(()) => String::new(),
        Err(e) => format!("{what} failed: {e}"),
    };
}

fn selected_name(inner: &MediaInner) -> Option<String> {
    let Ok(snap) = inner.snapshot.read() else {
        return None;
    };
    snap.selected.clone()
}

/// Read the current MPRIS state (D10): every bus name with the MPRIS
/// prefix that answers on its player object.
async fn read_state(conn: &zbus::Connection) -> Result<Vec<PlayerInfo>, String> {
    let dbus = zbus::fdo::DBusProxy::new(conn)
        .await
        .map_err(|e| format!("D-Bus unavailable: {e}"))?;
    let names = dbus.list_names().await.map_err(|e| e.to_string())?;
    let mut players = Vec::new();
    for name in names {
        if !name.as_str().starts_with(MPRIS_PREFIX) {
            continue;
        }
        let Some(info) = read_player(conn, name.as_str()).await else {
            debug!(bus_name = %name.as_str(), "media: MPRIS player not responding, skipping");
            continue;
        };
        players.push(info);
    }
    players.sort_by(|a, b| {
        a.identity
            .cmp(&b.identity)
            .then_with(|| a.bus_name.cmp(&b.bus_name))
    });
    Ok(players)
}

/// Read one player's identity + track state (D10). `None` when the
/// player is gone or not answering (e.g. an idle player controller).
async fn read_player(conn: &zbus::Connection, bus_name: &str) -> Option<PlayerInfo> {
    let root = MprisRootProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let player = MprisPlayerProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let identity = root.identity().await.ok()?;
    let identity = if identity.is_empty() {
        bus_name
            .strip_prefix(MPRIS_PREFIX)
            .unwrap_or(bus_name)
            .to_string()
    } else {
        identity
    };
    let status = player.playback_status().await.ok()?;
    let metadata = player.metadata().await.ok()?;
    let (title, artist, art) = extract_metadata(&metadata);
    Some(PlayerInfo {
        bus_name: bus_name.to_string(),
        identity,
        status,
        title,
        artist,
        art,
        can_play: player.can_play().await.unwrap_or(false),
        can_pause: player.can_pause().await.unwrap_or(false),
        can_go_next: player.can_go_next().await.unwrap_or(false),
        can_go_previous: player.can_go_previous().await.unwrap_or(false),
    })
}

/// Pull the display fields out of an MPRIS `Metadata` map (D10).
fn extract_metadata(meta: &HashMap<String, OwnedVariant>) -> (String, String, Option<String>) {
    let title = meta
        .get("xesam:title")
        .and_then(|v| v.downcast_ref::<String>().ok())
        .unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    let art = meta
        .get("mpris:artUrl")
        .and_then(|v| v.downcast_ref::<String>().ok())
        .and_then(|u| file_url_to_path(&u));
    (title, artist, art)
}

/// Convert a `file://` art URL to a local path (D10). Remote URLs are
/// not loaded in v1.
fn file_url_to_path(url: &str) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    (!path.is_empty()).then(|| path.to_string())
}

/// A transport control for the selected player (D10).
#[derive(Clone, Copy)]
enum Transport {
    PlayPause,
    Next,
    Previous,
}

/// Call a transport method on the player at `bus_name` (D10).
async fn transport(conn: &zbus::Connection, bus_name: &str, t: Transport) -> Result<(), String> {
    let proxy = MprisPlayerProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| format!("player unavailable: {e}"))?;
    let res = match t {
        Transport::PlayPause => proxy.play_pause().await,
        Transport::Next => proxy.next().await,
        Transport::Previous => proxy.previous().await,
    };
    res.map_err(|e| e.to_string())
}

async fn play_pause(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::PlayPause).await
}

async fn next_track(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::Next).await
}

async fn prev_track(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::Previous).await
}

/// Rebuild the player rows (main thread only).
fn rebuild_rows(
    list: &gtk4::ListBox,
    players: &[PlayerInfo],
    selected: Option<&str>,
    inner: Arc<MediaInner>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if players.is_empty() {
        let empty = gtk4::Label::new(Some("No media players"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for p in players {
        let row = gtk4::Button::builder().build();
        row.add_css_class("flat");
        row.add_css_class("media-row");
        if selected == Some(p.bus_name.as_str()) {
            row.add_css_class("media-selected");
        }
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let label = gtk4::Label::new(Some(&p.identity));
        label.set_hexpand(true);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let tag = gtk4::Label::new(Some(&p.status));
        tag.add_css_class("dim-label");
        hbox.append(&label);
        hbox.append(&tag);
        row.set_child(Some(&hbox));

        let inner = inner.clone();
        let bus_name = p.bus_name.clone();
        row.connect_clicked(move |_row| {
            let _ = inner.actions.send(Action::Select {
                bus_name: bus_name.clone(),
            });
        });
        list.append(&row);
    }
}

/// Whether the rendered rows differ from the new state (D10).
fn rows_changed(last: &[(String, String, String, String, String)], now: &[PlayerInfo]) -> bool {
    if last.len() != now.len() {
        return true;
    }
    last.iter().zip(now).any(|(l, p)| {
        l.0 != p.bus_name
            || l.1 != p.identity
            || l.2 != p.status
            || l.3 != p.title
            || l.4 != p.artist
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::wire::Variant;

    fn variant<T: Into<Variant<'static>>>(v: T) -> OwnedVariant {
        OwnedVariant::try_from(v.into()).unwrap()
    }

    #[test]
    fn file_url_parsing() {
        assert_eq!(
            file_url_to_path("file:///tmp/art.png").as_deref(),
            Some("/tmp/art.png")
        );
        assert_eq!(
            file_url_to_path("file://art.png").as_deref(),
            Some("art.png")
        );
        assert_eq!(file_url_to_path("http://example.com/a.png"), None);
        assert_eq!(file_url_to_path("file://"), None);
        assert_eq!(file_url_to_path(""), None);
    }

    #[test]
    fn metadata_extraction() {
        let mut meta: HashMap<String, OwnedVariant> = HashMap::new();
        meta.insert("xesam:title".into(), variant("Test Song".to_string()));
        meta.insert(
            "xesam:artist".into(),
            variant(vec!["Mock Artist".to_string()]),
        );
        meta.insert(
            "mpris:artUrl".into(),
            variant("file:///tmp/art.png".to_string()),
        );
        let (title, artist, art) = extract_metadata(&meta);
        assert_eq!(title, "Test Song");
        assert_eq!(artist, "Mock Artist");
        assert_eq!(art.as_deref(), Some("/tmp/art.png"));
    }

    #[test]
    fn metadata_missing_fields() {
        let meta: HashMap<String, OwnedVariant> = HashMap::new();
        let (title, artist, art) = extract_metadata(&meta);
        assert!(title.is_empty());
        assert!(artist.is_empty());
        assert!(art.is_none());
    }

    /// End-to-end against mock MPRIS players on a private bus (D10).
    /// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
    /// `just test-media`, which starts `dbus-run-session` +
    /// `tests/mock_mpris.py`.
    #[tokio::test]
    async fn mock_mpris_end_to_end() {
        if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
            eprintln!("skipping mock_mpris_end_to_end: run `just test-media`");
            return;
        }
        let conn = zbus::Connection::session().await.expect("session bus");

        // 1. Two players, sorted by identity, with metadata.
        let players = read_state(&conn).await.expect("read_state");
        let names: Vec<&str> = players.iter().map(|p| p.identity.as_str()).collect();
        assert_eq!(names, vec!["Mock Player One", "Mock Player Two"]);
        assert_eq!(players[0].status, "Playing");
        assert_eq!(players[0].title, "Test Song");
        assert_eq!(players[0].artist, "Mock Artist");
        assert_eq!(players[0].art.as_deref(), Some("/tmp/mock-art.png"));
        assert!(players[0].can_play);
        assert!(players[0].can_go_next);
        assert_eq!(players[1].status, "Paused");
        assert_eq!(players[1].title, "Other Song");
        assert!(players[1].art.is_none());

        // 2. PlayPause toggles the status.
        let bus2 = players[1].bus_name.clone();
        play_pause(&conn, &bus2).await.expect("play_pause");
        let players = read_state(&conn).await.expect("read_state 2");
        assert_eq!(players[1].status, "Playing");

        // 3. Next/Previous walk the mock track list.
        let bus1 = players[0].bus_name.clone();
        next_track(&conn, &bus1).await.expect("next");
        let players = read_state(&conn).await.expect("read_state 3");
        assert_eq!(players[0].title, "Test Song 2");
        prev_track(&conn, &bus1).await.expect("previous");
        let players = read_state(&conn).await.expect("read_state 4");
        assert_eq!(players[0].title, "Test Song");
    }

    impl MediaWidget {
        fn build_main_test(&self, host: &mut WidgetHost) -> gtk4::Widget {
            // Rich media view implementation.
            let content = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(10)
                .build();
            content.add_css_class("widget-content");
            content.add_css_class("media-main");

            let header = gtk4::Label::builder().label("Media").build();
            header.add_css_class("media-main-title");
            header.set_xalign(0.0);
            content.append(&header);

            let body = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(24)
                .build();
            body.set_vexpand(true);
            body.set_valign(gtk4::Align::Center);

            let art = gtk4::Image::new();
            art.set_pixel_size(220);
            art.add_css_class("media-main-art");
            art.set_icon_size(gtk4::IconSize::Large);
            art.set_icon_name(Some("audio-x-generic-symbolic"));
            art.set_valign(gtk4::Align::Center);
            body.append(&art);

            let details = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(8)
                .build();
            details.set_hexpand(true);
            details.set_valign(gtk4::Align::Center);

            let source_row = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(8)
                .build();
            let listening = gtk4::Label::builder().label("Listening from").build();
            listening.add_css_class("dim-label");
            let source = gtk4::Label::builder().label("—").build();
            source.add_css_class("media-main-source");
            source.set_hexpand(true);
            source.set_xalign(0.0);
            source.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            source_row.append(&listening);
            source_row.append(&source);
            details.append(&source_row);

            let title = gtk4::Label::builder().label("No media players").build();
            title.add_css_class("media-main-track");
            title.set_xalign(0.0);
            title.set_wrap(true);
            title.set_max_width_chars(26);
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let artist = gtk4::Label::builder().label("").build();
            artist.add_css_class("media-main-artist");
            artist.set_xalign(0.0);
            artist.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            details.append(&title);
            details.append(&artist);

            let controls = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(12)
                .build();
            controls.set_halign(gtk4::Align::Center);
            controls.set_margin_top(10);
            let prev = gtk4::Button::builder().icon_name("media-seek-backward-symbolic").build();
            let play = gtk4::Button::builder().icon_name("media-playback-start-symbolic").build();
            let next = gtk4::Button::builder().icon_name("media-seek-forward-symbolic").build();
            for (button, css) in [(&prev, "media-main-prev"), (&play, "media-main-play"), (&next, "media-main-next")] {
                button.add_css_class("media-main-control");
                button.add_css_class(css);
            }
            controls.append(&prev);
            controls.append(&play);
            controls.append(&next);
            details.append(&controls);

            let status = gtk4::Label::builder().label("").build();
            status.add_css_class("dim-label");
            status.set_xalign(0.0);
            status.set_wrap(true);
            details.append(&status);
            body.append(&details);
            content.append(&body);

            let list = gtk4::ListBox::new();
            list.add_css_class("media-main-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            let scroll = gtk4::ScrolledWindow::new();
            scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
            scroll.set_max_content_height(70);
            scroll.set_child(Some(&list));
            content.append(&scroll);

            let inner = self.inner.clone();
            let id = self.id();
            let inner_play = inner.clone();
            play.connect_clicked(move |_button| { let _ = inner_play.actions.send(Action::PlayPause); });
            let inner_next = inner.clone();
            next.connect_clicked(move |_button| { let _ = inner_next.actions.send(Action::Next); });
            let inner_prev = inner.clone();
            prev.connect_clicked(move |_button| { let _ = inner_prev.actions.send(Action::Previous); });

            let art_weak = art.downgrade();
            let source_weak = source.downgrade();
            let title_weak = title.downgrade();
            let artist_weak = artist.downgrade();
            let prev_weak = prev.downgrade();
            let play_weak = play.downgrade();
            let next_weak = next.downgrade();
            let status_weak = status.downgrade();
            let _list_weak = list.downgrade();
            let _last_rendered = std::cell::RefCell::new(Vec::<(String, String, String, String, String)>::new());
            let last_art = std::cell::RefCell::new(None::<String>);

            host.register(id, Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else { return; };
                let selected = snap.selected.as_deref()
                    .and_then(|sel| snap.players.iter().find(|p| p.bus_name == sel));

                if let Some(source) = source_weak.upgrade() {
                    source.set_text(selected.map(|p| p.identity.as_str()).unwrap_or("—"));
                }
                if let Some(title) = title_weak.upgrade() {
                    title.set_text(match selected {
                        Some(p) if !p.title.is_empty() => p.title.as_str(),
                        Some(_) => "Untitled track",
                        None if snap.players.is_empty() => "No media players",
                        None => "Select a player",
                    });
                }
                if let Some(artist) = artist_weak.upgrade() {
                    artist.set_text(selected.map(|p| p.artist.as_str()).unwrap_or_default());
                }

                if let Some(art) = art_weak.upgrade() {
                    let art_path = selected.and_then(|p| p.art.clone()).filter(|p| Path::new(p).exists());
                    if last_art.borrow().as_ref() != art_path.as_ref() {
                        *last_art.borrow_mut() = art_path.clone();
                        if let Some(path) = art_path.as_deref() { art.set_from_file(Some(path)); }
                        else { art.set_icon_name(Some("audio-x-generic-symbolic")); }
                    }
                }

                let (can_prev, can_play, can_next, playing) = match selected {
                    Some(p) => (p.can_go_previous, p.can_play || p.can_pause, p.can_go_next, p.status == "Playing"),
                    None => (false, false, false, false),
                };
                if let Some(prev) = prev_weak.upgrade() { prev.set_sensitive(can_prev); }
                if let Some(play) = play_weak.upgrade() {
                    play.set_sensitive(can_play);
                    play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
                }
                if let Some(next) = next_weak.upgrade() { next.set_sensitive(can_next); }
                if let Some(status) = status_weak.upgrade() { status.set_text(&snap.status); }
            }));

            content.upcast()
        }
    }
}
