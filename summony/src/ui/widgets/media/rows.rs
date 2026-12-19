//! Player-row rendering (D10): rebuilds the GTK player rows (main
//! thread only).

use std::cell::RefCell;
use std::sync::Arc;

use gtk4::prelude::*;

use super::mpris::PlayerInfo;
use super::state::{Action, MediaInner};

/// The fields shown in a player row; compared to detect row changes (D10).
pub(super) type RowKey = (String, String, String, String, String);

/// The rendered-row key for a player (D10).
pub(super) fn row_key(p: &PlayerInfo) -> RowKey {
    (
        p.bus_name.clone(),
        p.identity.clone(),
        p.status.clone(),
        p.title.clone(),
        p.artist.clone(),
    )
}

/// Rebuild the player rows when they differ from `players` (D10).
pub(super) fn refresh_rows(
    list: &gtk4::ListBox,
    last_rendered: &RefCell<Vec<RowKey>>,
    players: &[PlayerInfo],
    selected: Option<&str>,
    inner: Arc<MediaInner>,
) {
    if !rows_changed(&last_rendered.borrow(), players) {
        return;
    }
    rebuild_rows(list, players, selected, inner);
    *last_rendered.borrow_mut() = players.iter().map(row_key).collect();
}

/// Rebuild the player rows (main thread only).
pub(super) fn rebuild_rows(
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
pub(super) fn rows_changed(last: &[RowKey], now: &[PlayerInfo]) -> bool {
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
