//! Compact-panel refresh (D10): pushes the latest snapshot into the
//! panel widgets (main thread only).

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use gtk4::prelude::*;

use super::WidgetHost;
use super::compact::CompactView;
use super::rows;
use super::state::MediaInner;

/// Register the refresh closure: pushes the latest snapshot into the
/// panel's list, track line, art, and transport buttons.
pub(super) fn register(
    host: &mut WidgetHost,
    id: &'static str,
    inner: Arc<MediaInner>,
    view: &CompactView,
) {
    let list_weak = view.list.downgrade();
    let title_weak = view.title.downgrade();
    let artist_weak = view.artist.downgrade();
    let art_weak = view.art.downgrade();
    let prev_weak = view.prev.downgrade();
    let pp_weak = view.pp.downgrade();
    let next_weak = view.next.downgrade();
    let status_weak = view.status.downgrade();
    let last_rendered = RefCell::new(Vec::<rows::RowKey>::new());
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

            if let Some(list) = list_weak.upgrade() {
                rows::refresh_rows(
                    &list,
                    &last_rendered,
                    &snap.players,
                    snap.selected.as_deref(),
                    inner.clone(),
                );
            }

            let (track_title, track_artist) = match selected {
                Some(p) => (p.title.clone(), p.artist.clone()),
                None if snap.players.is_empty() => ("No media players".to_string(), String::new()),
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
}
