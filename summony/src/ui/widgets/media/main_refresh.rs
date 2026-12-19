//! Main-view refresh (D10): pushes the latest snapshot into the
//! main-view widgets (main thread only).

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use gtk4::prelude::*;

use super::WidgetHost;
use super::main_view::MainView;
use super::state::MediaInner;

/// Register the refresh closure: pushes the latest snapshot into the
/// labels, art, and transport buttons.
pub(super) fn register(
    host: &mut WidgetHost,
    id: &'static str,
    inner: Arc<MediaInner>,
    view: &MainView,
) {
    let art_weak = view.art.downgrade();
    let source_weak = view.source.downgrade();
    let title_weak = view.title.downgrade();
    let artist_weak = view.artist.downgrade();
    let prev_weak = view.prev.downgrade();
    let play_weak = view.play.downgrade();
    let next_weak = view.next.downgrade();
    let status_weak = view.status.downgrade();
    let last_art = RefCell::new(None::<String>);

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
}
