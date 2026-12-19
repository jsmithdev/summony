use std::cell::Cell;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;

use crate::config::Sidebar as SidebarSide;
use crate::ui::later;

/// Sidebar keyboard: an arrow toward the dock opens it from the search
/// entry (with the cursor at the dock-side edge) and moves focus into
/// the first panel; an arrow back toward the main area closes it from
/// inside the dock. The entry's controller runs in the capture phase so
/// it can intercept the arrow before the entry moves the cursor; key
/// events bubble from the focus widget, so widgets that consume arrows
/// (e.g. the Wi-Fi password entry) keep normal behavior.
///
/// Returns the dock side as seen by the menu button's key controller;
/// kept in sync on hot-reload so the right arrow opens the right dock.
pub(super) fn attach(
    entry: &gtk4::Entry,
    left_revealer: &gtk4::Revealer,
    right_revealer: &gtk4::Revealer,
    side: SidebarSide,
) -> Rc<Cell<SidebarSide>> {
    let side_cell = Rc::new(Cell::new(side));
    {
        let side = side_cell.clone();
        let entry = entry.clone();
        let entry_for_keys = entry.clone();
        let entry_keys = gtk4::EventControllerKey::new();
        entry_keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        entry_keys.connect_key_pressed(move |_ctrl, keyval, _code, state| {
            if state.contains(gdk::ModifierType::CONTROL_MASK)
                && matches!(keyval, gdk::Key::Return | gdk::Key::KP_Enter)
            {
                later(|s| s.ui.show_selected_actions());
                return glib::Propagation::Stop;
            }
            let toward = match side.get() {
                SidebarSide::Left => gdk::Key::Left,
                SidebarSide::Right => gdk::Key::Right,
                SidebarSide::None => return glib::Propagation::Proceed,
            };
            if keyval != toward {
                return glib::Propagation::Proceed;
            }
            // Only at the dock-side edge of the text: Left with the
            // cursor at the start, Right with it at the end.
            let at_edge = if toward == gdk::Key::Left {
                entry_for_keys.position() == 0
            } else {
                entry_for_keys.position() >= entry_for_keys.text_length() as i32
            };
            if !at_edge {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.open_sidebar_and_focus_dock());
            glib::Propagation::Stop
        });
        entry.add_controller(entry_keys);
    }
    {
        let dock_keys = gtk4::EventControllerKey::new();
        dock_keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| {
            if keyval != gdk::Key::Right {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.close_sidebar_and_focus_menu());
            glib::Propagation::Stop
        });
        left_revealer.add_controller(dock_keys);
    }
    {
        let dock_keys = gtk4::EventControllerKey::new();
        dock_keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| {
            if keyval != gdk::Key::Left {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.close_sidebar_and_focus_menu());
            glib::Propagation::Stop
        });
        right_revealer.add_controller(dock_keys);
    }
    side_cell
}
