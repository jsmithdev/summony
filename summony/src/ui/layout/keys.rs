use gtk4::gdk;
use gtk4::prelude::*;

use crate::ui::iris::IrisWindow;
use crate::ui::later;

/// Card keys: Escape hides the launcher, Up/Down move the results
/// selection.
pub(super) fn attach_window(window: &IrisWindow) {
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| match keyval {
        gdk::Key::Escape => {
            later(|s| {
                let _ = s.ui.hide();
            });
            glib::Propagation::Stop
        }
        gdk::Key::Up => {
            later(|s| s.ui.key_up());
            glib::Propagation::Stop
        }
        gdk::Key::Down => {
            later(|s| s.ui.key_down());
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    window.add_controller(keys);
}

/// View navigation: Ctrl+arrow cycles through the main views (search,
/// Bluetooth, Wi-Fi, Media, Audio). The capture phase is required — the
/// search entry consumes plain Ctrl+arrow (word cursor) before
/// bubble-phase controllers would see it.
pub(super) fn attach_nav(window: &IrisWindow) {
    let nav_keys = gtk4::EventControllerKey::new();
    nav_keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    nav_keys.connect_key_pressed(move |_ctrl, keyval, _code, state| {
        // Ctrl+arrow only: Ctrl+Shift+arrow must fall through to the
        // entry's word-selection behavior.
        if !state.contains(gdk::ModifierType::CONTROL_MASK)
            || state.contains(gdk::ModifierType::SHIFT_MASK)
        {
            return glib::Propagation::Proceed;
        }
        match keyval {
            gdk::Key::Right => {
                later(|s| s.ui.nav_view(1));
                glib::Propagation::Stop
            }
            gdk::Key::Left => {
                later(|s| s.ui.nav_view(-1));
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(nav_keys);
}
