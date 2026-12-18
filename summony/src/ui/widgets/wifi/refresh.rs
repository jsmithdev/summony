//! Panel wiring + refresh (D8): connects the signal handlers and
//! registers the panel's refresh closure (main thread only).

use std::sync::Arc;

use gtk4::prelude::*;

use crate::ui::widgets::WidgetHost;

use super::panel::Panel;
use super::rows::{rebuild_rows, rows_changed, submit_connect};
use super::{Action, WifiInner};

/// Connect the signal handlers and register the panel's refresh closure
/// with `host` (D8).
pub(super) fn register_refresh(
    panel: &Panel,
    host: &mut WidgetHost,
    id: &'static str,
    inner: Arc<WifiInner>,
) {
    // Radio: forward the intended state; the switch only flips when
    // the snapshot confirms it (D8).
    let inner_radio = inner.clone();
    panel.radio.connect_state_set(move |_radio, target| {
        let _ = inner_radio.actions.send(Action::ToggleRadio { target });
        glib::Propagation::Stop
    });

    // Connect button / Enter in the password entry.
    let inner_btn = inner.clone();
    let entry_weak = panel.pass_entry.downgrade();
    panel.connect_btn.connect_clicked(move |_btn| {
        submit_connect(&inner_btn, entry_weak.upgrade().as_ref());
    });
    let inner_entry = inner.clone();
    panel.pass_entry.connect_activate(move |entry| {
        submit_connect(&inner_entry, Some(entry));
    });

    let radio_weak = panel.radio.downgrade();
    let current_weak = panel.current.downgrade();
    let list_weak = panel.list.downgrade();
    let pass_row_weak = panel.pass_row.downgrade();
    let status_weak = panel.status.downgrade();
    // Last rendered rows, for change detection (main thread only).
    let last_rendered = std::cell::RefCell::new(Vec::<(String, u8, bool)>::new());

    host.register(
        id,
        Box::new(move || {
            let Ok(snap) = inner.snapshot.read() else {
                return;
            };
            let Some(radio) = radio_weak.upgrade() else {
                return;
            };
            radio.set_sensitive(snap.available);
            if radio.state() != snap.wireless_enabled {
                radio.set_active(snap.wireless_enabled);
            }
            if let Some(current) = current_weak.upgrade() {
                current.set_text(&match (&snap.current, snap.available) {
                    (Some(name), true) => format!("Connected: {name}"),
                    (None, true) => "Not connected".to_string(),
                    (_, false) => "Wi-Fi unavailable".to_string(),
                });
            }
            if let Some(list) = list_weak.upgrade() {
                let changed = rows_changed(&last_rendered.borrow(), &snap.networks);
                if changed {
                    rebuild_rows(&list, &snap.networks, inner.clone(), pass_row_weak.clone());
                    *last_rendered.borrow_mut() = snap
                        .networks
                        .iter()
                        .map(|n| (n.ssid.clone(), n.strength, n.locked))
                        .collect();
                }
            }
            if let Some(pass_row) = pass_row_weak.upgrade() {
                pass_row.set_visible(snap.selected.is_some() && snap.available);
            }
            if let Some(status) = status_weak.upgrade() {
                status.set_text(&snap.status);
            }
        }),
    );
}
