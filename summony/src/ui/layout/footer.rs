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
    let hints = gtk4::Label::builder()
        .label("↵ select · ctrl+→ bluetooth/wifi/media/audio · esc close")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    (footer, mode)
}
