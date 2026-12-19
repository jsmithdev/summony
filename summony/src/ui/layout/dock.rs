use gtk4::prelude::*;

use super::SIDEBAR_WIDTH;

/// A sidebar dock (D7); `Sidebar::rebuild` fills the active one. The
/// fixed width gives the slide animation a defined extent.
pub(super) fn build_dock() -> gtk4::Box {
    let dock = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    dock.add_css_class("sidebar-dock");
    dock.set_size_request(SIDEBAR_WIDTH, -1);
    dock
}

/// A slide-in revealer around a sidebar dock: hidden until the menu
/// button reveals it. When the slide finishes closed the revealer is
/// hidden too (see [`hide_when_closed`]), so a closed dock takes no
/// layout space (no box spacing).
pub(super) fn build_revealer(
    dock: &gtk4::Box,
    transition: gtk4::RevealerTransitionType,
) -> gtk4::Revealer {
    let revealer = gtk4::Revealer::builder().child(dock).build();
    revealer.add_css_class("sidebar-revealer");
    revealer.set_transition_type(transition);
    revealer.set_transition_duration(200);
    revealer.set_reveal_child(false);
    revealer.set_visible(false);
    revealer
}

/// Hide the revealer once the close slide has finished, so a closed dock
/// takes no layout space. The gtk4 0.11 bindings expose no
/// transition-completed signal, so this is a timed check (idempotent).
pub fn hide_when_closed(revealer: &gtk4::Revealer) {
    let rev = revealer.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
        if !rev.is_child_revealed() {
            rev.set_visible(false);
        }
        glib::ControlFlow::Break
    });
}
