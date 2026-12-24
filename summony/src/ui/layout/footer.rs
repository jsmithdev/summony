use gtk4::accessible::Property;
use gtk4::prelude::*;

use crate::ui::later;

/// The search view's footer: the mode name (start) and the key hints
/// (center).
pub(super) fn build_footer() -> (gtk4::CenterBox, gtk4::Label) {
    let footer = gtk4::CenterBox::builder().build();
    footer.add_css_class("key-hints");
    let mode = gtk4::Label::builder().label("Apps").build();
    mode.add_css_class("dim-label");
    mode.add_css_class("mode-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    // Clicking the mode name shows the search prefix hotkeys.
    let click = gtk4::GestureClick::new();
    click.connect_released(move |_gesture, _n_press, _x, _y| {
        later(|s| s.ui.show_hotkeys());
    });
    mode.add_controller(click);
    // GTK4 CSS has no `cursor` property; set the pointer cursor via the API
    // so the clickable mode label reads as interactive.
    if let Some(cursor) = gtk4::gdk::Cursor::from_name("pointer", None) {
        mode.set_cursor(Some(&cursor));
    }
    // The consolidated hint row: navigation, activation, view cycling,
    // and close — one quiet line instead of two scattered hints.
    let hints = gtk4::Label::builder()
        .label("↑↓ navigate · ↵ select · ctrl+→ views · esc close")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    (footer, mode)
}
