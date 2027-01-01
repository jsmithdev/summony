//! Row menu (D16): the per-row popover with what summony can do itself —
//! open the entry's link, copy its text, dismiss it, and mute/unmute its
//! app. Main view only; the dock panel rows stay read-only (D13's
//! compact design). Unlike the search-results popover, activating an
//! item never closes the launcher: a notification row is a reading
//! surface, not a query result.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;
use modron::Action;
use tokio::sync::mpsc;

use super::Action as NotifAction;
use super::muted;
use super::state::{Entry, entry_urls};
use crate::ui::widgets::post_refresh;

/// The id the notif widget registers its refresh closures under —
/// posting it after a mute toggle refreshes both the dock panel (the
/// bell badge) and the main view (D16).
const REFRESH_ID: &str = "notifications";

/// Show the row menu anchored to `anchor` (D16). `actions` is the
/// widget's intent channel (dismiss routes through the background task).
/// Main loop thread only.
pub(super) fn show_row_menu(
    anchor: &gtk4::Widget,
    entry: &Entry,
    actions: &mpsc::UnboundedSender<NotifAction>,
) {
    let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
    // Open link first when the entry carries a URL (D16). The whole-row
    // click covers the single-URL case; the menu covers the rest.
    if let Some(url) = entry_urls(entry).into_iter().next() {
        items.push((
            "Open link".to_string(),
            Box::new(move || {
                if let Some(display) = gdk::Display::default() {
                    crate::actions::execute(&Action::OpenUrl(url.clone()), &display.clipboard());
                }
            }),
        ));
    }
    {
        // Copy the full notification text: summary, then body (D16);
        // an empty body copies the summary alone.
        let text = if entry.body.is_empty() {
            entry.summary.clone()
        } else {
            format!("{}\n{}", entry.summary, entry.body)
        };
        items.push((
            "Copy text".to_string(),
            Box::new(move || {
                if let Some(display) = gdk::Display::default() {
                    crate::actions::execute(&Action::CopyText(text.clone()), &display.clipboard());
                }
            }),
        ));
    }
    {
        let entry = entry.clone();
        let actions = actions.clone();
        items.push((
            "Dismiss".to_string(),
            Box::new(move || {
                let _ = actions.send(NotifAction::DismissEntry(entry.clone()));
            }),
        ));
    }
    {
        let app = entry.app.clone();
        let label = if muted::is_muted(&app) {
            format!("Unmute {app}")
        } else {
            format!("Mute {app}")
        };
        items.push((
            label,
            Box::new(move || {
                // Runtime-only mute set (D16): flip it, then refresh so
                // the bell badge drops (or regains) the app's count.
                muted::toggle(&app);
                post_refresh(REFRESH_ID);
            }),
        ));
    }

    let popover = gtk4::Popover::new();
    popover.set_has_arrow(false);
    popover.set_position(gtk4::PositionType::Bottom);
    popover.set_parent(anchor);
    popover.add_css_class("item-menu-popover");
    let menu = gtk4::ListBox::new();
    menu.set_selection_mode(gtk4::SelectionMode::None);
    menu.add_css_class("item-menu");
    menu.add_css_class("boxed-list");
    menu.set_hexpand(true);
    menu.set_halign(gtk4::Align::Fill);
    let popover_weak = popover.downgrade();
    let buttons: Rc<RefCell<Vec<gtk4::Button>>> = Rc::new(RefCell::new(Vec::new()));
    let selected = Rc::new(Cell::new(0usize));
    for (label, action) in items {
        let label_widget = gtk4::Label::new(Some(&label));
        label_widget.set_xalign(0.0);
        label_widget.set_hexpand(true);
        let button = gtk4::Button::builder().child(&label_widget).build();
        button.add_css_class("flat");
        button.set_hexpand(true);
        button.set_halign(gtk4::Align::Fill);
        let popover_weak = popover_weak.clone();
        button.connect_clicked(move |_| {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            action();
        });
        menu.append(&button);
        buttons.borrow_mut().push(button);
    }
    popover.set_child(Some(&menu));
    let popover_weak = popover.downgrade();
    popover.connect_closed(move |_| {
        if let Some(popover) = popover_weak.upgrade() {
            popover.unparent();
        }
    });
    popover.popup();

    // Menu keys, mirroring the search-results popover: the autohide
    // popover's ListBox otherwise ignores Enter. Escape pops the menu
    // down and stops — it must not fall through to the window's
    // hide-on-Escape path.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let buttons_for_keys = buttons.clone();
    let selected_for_keys = selected.clone();
    let popover_for_keys = popover.downgrade();
    keys.connect_key_pressed(move |_controller, keyval, _code, _state| match keyval {
        gtk4::gdk::Key::Up => {
            let buttons = buttons_for_keys.borrow();
            if buttons.is_empty() {
                return glib::Propagation::Proceed;
            }
            let next = if selected_for_keys.get() == 0 {
                buttons.len() - 1
            } else {
                selected_for_keys.get() - 1
            };
            selected_for_keys.set(next);
            if let Some(button) = buttons.get(next) {
                button.grab_focus();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Down => {
            let buttons = buttons_for_keys.borrow();
            if buttons.is_empty() {
                return glib::Propagation::Proceed;
            }
            let next = (selected_for_keys.get() + 1) % buttons.len();
            selected_for_keys.set(next);
            if let Some(button) = buttons.get(next) {
                button.grab_focus();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter => {
            let buttons = buttons_for_keys.borrow();
            let focused = buttons
                .iter()
                .find(|button| button.has_focus())
                .or_else(|| buttons.get(selected_for_keys.get()));
            if let Some(button) = focused {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        }
        gtk4::gdk::Key::Escape => {
            if let Some(popover) = popover_for_keys.upgrade() {
                popover.popdown();
            }
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    popover.add_controller(keys);

    if let Some(button) = buttons.borrow().first() {
        button.grab_focus();
    }
}
