use gtk4::accessible::Property;
use gtk4::prelude::*;

use crate::ui::later;

/// The bottom bar: the settings gear in the bottom-right corner. The key
/// hints live in each view's footer, so the bar stays quiet.
pub(super) fn build_bottom_bar() -> gtk4::CenterBox {
    let bottom_bar = gtk4::CenterBox::builder().build();
    bottom_bar.add_css_class("bottom-bar");
    let settings_gear = gtk4::Button::builder().build();
    settings_gear.add_css_class("settings-gear");
    settings_gear.set_icon_name("emblem-system-symbolic");
    settings_gear.update_property(&[Property::Label("Settings")]);
    settings_gear.set_tooltip_text(Some("Settings"));
    settings_gear.connect_clicked(move |_| later(|s| s.ui.toggle_settings()));
    bottom_bar.set_end_widget(Some(&settings_gear));
    bottom_bar
}
