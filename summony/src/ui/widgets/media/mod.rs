//! Media widget (D10): MPRIS over session-bus D-Bus — player list,
//! current track + artist + art, and play/pause/next/prev controls.
//! Degrades to a "no players" panel when no MPRIS players are present.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! MPRIS players, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod mpris;
mod rows;

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;

use super::{TopBar, Widget, WidgetHost, post_refresh};
use mpris::PlayerInfo;

/// How often the widget re-reads MPRIS state.
const POLL: Duration = Duration::from_secs(2);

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
        let prev = gtk4::Button::builder()
            .icon_name("media-seek-backward-symbolic")
            .build();
        let play = gtk4::Button::builder()
            .icon_name("media-playback-start-symbolic")
            .build();
        let next = gtk4::Button::builder()
            .icon_name("media-seek-forward-symbolic")
            .build();
        for (button, css) in [
            (&prev, "media-main-prev"),
            (&play, "media-main-play"),
            (&next, "media-main-next"),
        ] {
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
        play.connect_clicked(move |_button| {
            let _ = inner_play.actions.send(Action::PlayPause);
        });
        let inner_next = inner.clone();
        next.connect_clicked(move |_button| {
            let _ = inner_next.actions.send(Action::Next);
        });
        let inner_prev = inner.clone();
        prev.connect_clicked(move |_button| {
            let _ = inner_prev.actions.send(Action::Previous);
        });

        let art_weak = art.downgrade();
        let source_weak = source.downgrade();
        let title_weak = title.downgrade();
        let artist_weak = artist.downgrade();
        let prev_weak = prev.downgrade();
        let play_weak = play.downgrade();
        let next_weak = next.downgrade();
        let status_weak = status.downgrade();
        let _list_weak = list.downgrade();
        let _last_rendered =
            std::cell::RefCell::new(Vec::<(String, String, String, String, String)>::new());
        let last_art = std::cell::RefCell::new(None::<String>);

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let selected = snap
                    .selected
                    .as_deref()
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
                    let art_path = selected
                        .and_then(|p| p.art.clone())
                        .filter(|p| Path::new(p).exists());
                    if last_art.borrow().as_ref() != art_path.as_ref() {
                        *last_art.borrow_mut() = art_path.clone();
                        if let Some(path) = art_path.as_deref() {
                            art.set_from_file(Some(path));
                        } else {
                            art.set_icon_name(Some("audio-x-generic-symbolic"));
                        }
                    }
                }

                let (can_prev, can_play, can_next, playing) = match selected {
                    Some(p) => (
                        p.can_go_previous,
                        p.can_play || p.can_pause,
                        p.can_go_next,
                        p.status == "Playing",
                    ),
                    None => (false, false, false, false),
                };
                if let Some(prev) = prev_weak.upgrade() {
                    prev.set_sensitive(can_prev);
                }
                if let Some(play) = play_weak.upgrade() {
                    play.set_sensitive(can_play);
                    play.set_icon_name(if playing {
                        "media-playback-pause-symbolic"
                    } else {
                        "media-playback-start-symbolic"
                    });
                }
                if let Some(next) = next_weak.upgrade() {
                    next.set_sensitive(can_next);
                }
                if let Some(status) = status_weak.upgrade() {
                    status.set_text(&snap.status);
                }
            }),
        );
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
        pp_btn.connect_clicked(move |_btn| {
            let _ = inner_pp.actions.send(Action::PlayPause);
        });
        let inner_next = inner.clone();
        next_btn.connect_clicked(move |_btn| {
            let _ = inner_next.actions.send(Action::Next);
        });
        let inner_prev = inner.clone();
        prev_btn.connect_clicked(move |_btn| {
            let _ = inner_prev.actions.send(Action::Previous);
        });

        let list_weak = list.downgrade();
        let title_weak = title.downgrade();
        let artist_weak = artist.downgrade();
        let art_weak = art.downgrade();
        let prev_weak = prev_btn.downgrade();
        let pp_weak = pp_btn.downgrade();
        let next_weak = next_btn.downgrade();
        let status_weak = status.downgrade();
        let last_rendered =
            std::cell::RefCell::new(Vec::<(String, String, String, String, String)>::new());
        let last_art = std::cell::RefCell::new(None::<String>);

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                let selected = snap
                    .selected
                    .as_deref()
                    .and_then(|sel| snap.players.iter().find(|p| p.bus_name == sel));

                if let Some(list) = list_weak.upgrade() {
                    let changed = rows::rows_changed(&last_rendered.borrow(), &snap.players);
                    if changed {
                        rows::rebuild_rows(
                            &list,
                            &snap.players,
                            snap.selected.as_deref(),
                            inner.clone(),
                        );
                        *last_rendered.borrow_mut() = snap
                            .players
                            .iter()
                            .map(|p| {
                                (
                                    p.bus_name.clone(),
                                    p.identity.clone(),
                                    p.status.clone(),
                                    p.title.clone(),
                                    p.artist.clone(),
                                )
                            })
                            .collect();
                    }
                }

                let (track_title, track_artist) = match selected {
                    Some(p) => (p.title.clone(), p.artist.clone()),
                    None if snap.players.is_empty() => {
                        ("No media players".to_string(), String::new())
                    }
                    None => ("Select a player".to_string(), String::new()),
                };
                if let Some(title) = title_weak.upgrade() {
                    title.set_text(&track_title);
                }
                if let Some(artist) = artist_weak.upgrade() {
                    artist.set_text(&track_artist);
                }

                if let Some(art_img) = art_weak.upgrade() {
                    let art_path = selected
                        .and_then(|p| p.art.clone())
                        .filter(|p| Path::new(p).exists());
                    if last_art.borrow().as_ref() != art_path.as_ref() {
                        *last_art.borrow_mut() = art_path.clone();
                        art_img.set_from_file(art_path.as_deref());
                    }
                }

                let (can_prev, can_pp, can_next, playing) = match selected {
                    Some(p) => (
                        p.can_go_previous,
                        p.can_play || p.can_pause,
                        p.can_go_next,
                        p.status == "Playing",
                    ),
                    None => (false, false, false, false),
                };
                if let Some(prev) = prev_weak.upgrade() {
                    prev.set_sensitive(can_prev);
                }
                if let Some(pp) = pp_weak.upgrade() {
                    pp.set_sensitive(can_pp);
                    pp.set_label(if playing { "Pause" } else { "Play" });
                }
                if let Some(next) = next_weak.upgrade() {
                    next.set_sensitive(can_next);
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
                        actions::handle_action(&inner, action).await;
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
    match mpris::read_state(&conn).await {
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
