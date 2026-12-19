//! Network-row rendering (D8): rebuilds the GTK rows, detects changes,
//! and submits the pending connection (main thread only).

use std::sync::Arc;

use gtk4::prelude::*;

use super::state::NetworkInfo;
use super::{Action, WifiInner};

/// Submit the pending connection (D8): the selected SSID plus the
/// password entry's text (empty = open network).
pub(super) fn submit_connect(inner: &WifiInner, entry: Option<&gtk4::Entry>) {
    let Ok(snap) = inner.snapshot.read() else {
        return;
    };
    let Some(selected) = snap.selected.clone() else {
        return;
    };
    let psk = entry.map(|e| e.text().to_string()).unwrap_or_default();
    if let Some(entry) = entry {
        entry.set_text("");
    }
    let _ = inner.actions.send(Action::Connect {
        ssid: selected.into_bytes(),
        psk: if psk.is_empty() { None } else { Some(psk) },
    });
}

/// Rebuild the network rows (main thread only).
pub(super) fn rebuild_rows(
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
pub(super) fn rows_changed(last: &[(String, u8, bool)], now: &[NetworkInfo]) -> bool {
    if last.len() != now.len() {
        return true;
    }
    last.iter()
        .zip(now)
        .any(|((ls, lst, ll), n)| ls != &n.ssid || *ll != n.locked || lst / 10 != n.strength / 10)
}
