//! Launcher window layout: builds the card window, its views, and the
//! sidebar docks into a [`Layout`].

mod bottom_bar;
mod build;
mod clock;
mod dock;
mod focus;
mod footer;
mod hotkeys;
mod keys;
mod middle;
mod scrim;
mod search;
mod settings;
mod sidebar_keys;
mod top_bar;
mod views;
mod window;
mod workspaces;

pub(super) use build::build;
pub(super) use dock::hide_when_closed;
pub(super) use focus::first_focusable;
pub(super) use hotkeys::show_hotkeys_popover;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::config::Sidebar as SidebarSide;
use crate::ui::widgets::Widget;

use super::iris::IrisWindow;

pub(super) const WINDOW_WIDTH: i32 = 680;
pub(super) const WINDOW_HEIGHT: i32 = 480;
pub(super) const SIDEBAR_WIDTH: i32 = 260;

/// Window width for the sidebar state (D7): the dock adds a fixed column
/// only while the sidebar is open.
pub(super) fn window_width(open: bool) -> i32 {
    if open {
        WINDOW_WIDTH + SIDEBAR_WIDTH
    } else {
        WINDOW_WIDTH
    }
}

pub(super) type ShowTiming = Arc<Mutex<Option<Instant>>>;

pub(super) struct Layout {
    pub(super) window: IrisWindow,
    /// Fullscreen scrim behind the card (Material's "scrim"): a separate
    /// layer window (`top`, below the card's `overlay`) that darkens the
    /// desktop. It shares the card's iris reveal — the same circle, same
    /// center, same radius — and is hidden/shown with the card.
    pub(super) scrim: IrisWindow,
    pub(super) bell: gtk4::Button,
    pub(super) bell_badge: gtk4::Label,
    pub(super) search_entry: gtk4::Entry,
    pub(super) model: gtk4::gio::ListStore,
    pub(super) selection: gtk4::SingleSelection,
    pub(super) clock_source: glib::SourceId,
    /// The top-bar clock label (re-rendered on 1 s ticks and when the
    /// 12 h/24 h format changes).
    pub(super) clock_label: gtk4::Label,
    /// Hyprland workspace row: a flat number per in-use workspace plus
    /// one empty slot; hidden on other compositors.
    pub(super) workspaces_row: gtk4::Box,
    /// Settings bottom sheet (slides up from the bottom of the main area).
    pub(super) settings_revealer: gtk4::Revealer,
    /// 12 h/24 h clock radios inside the settings sheet (GTK4 has no
    /// RadioButton: these are check buttons with the `radio` style class).
    pub(super) clock_12h_radio: gtk4::CheckButton,
    pub(super) clock_24h_radio: gtk4::CheckButton,
    pub(super) mode_label: gtk4::Label,
    /// The search view's results area (scroller + empty state); the
    /// `searching` class dims it while a query is running.
    pub(super) results_area: gtk4::Box,
    pub(super) left_dock: gtk4::Box,
    pub(super) right_dock: gtk4::Box,
    pub(super) left_revealer: gtk4::Revealer,
    pub(super) right_revealer: gtk4::Revealer,
    /// Dock side as seen by the menu button's key controller; kept in
    /// sync on hot-reload so the right arrow opens the right dock.
    pub(super) side_cell: Rc<Cell<SidebarSide>>,
    /// Holds the search view and the system views; GtkStack slides
    /// between them (transform-based, no per-frame re-layout).
    pub(super) view_stack: gtk4::Stack,
    /// Bluetooth view column (stack child "bluetooth").
    pub(super) bt_col: gtk4::Box,
    /// The main view's Bluetooth widget (its own instance, refreshed
    /// through the controller's `main_widgets` host).
    pub(super) bt: Arc<dyn Widget>,
    /// Media view column (stack child "media").
    pub(super) media_col: gtk4::Box,
    /// The main view's media widget, independent from the sidebar instance.
    pub(super) media: Arc<dyn Widget>,
    /// Wi-Fi view column (stack child "wifi").
    pub(super) wifi_col: gtk4::Box,
    /// The main view's Wi-Fi widget, independent from the sidebar instance.
    pub(super) wifi: Arc<dyn Widget>,
    /// Audio-sources view column (stack child "audio").
    pub(super) audio_col: gtk4::Box,
    /// The main view's audio-sources widget, independent from the
    /// sidebar instance.
    pub(super) audio: Arc<dyn Widget>,
    /// Notifications view column (stack child "notif").
    pub(super) notif_col: gtk4::Box,
    /// The main view's notifications widget, independent from the
    /// sidebar instance (read/unread state is view-local).
    pub(super) notif: Arc<dyn Widget>,
}
