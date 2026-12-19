use gtk4::accessible::Property;
use gtk4::prelude::*;

use crate::ui::later;

/// The settings bottom sheet: a title row with a close button, and the
/// first setting — a radio pair for the 12 h/24 h clock format.
pub(super) fn build_settings(
    clock_12h: bool,
) -> (gtk4::Revealer, gtk4::CheckButton, gtk4::CheckButton) {
    let sheet = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    sheet.add_css_class("settings-sheet");
    let header = gtk4::CenterBox::builder().build();
    let title = gtk4::Label::builder().label("Settings").build();
    title.add_css_class("settings-title");
    let close = gtk4::Button::builder().build();
    close.add_css_class("settings-close");
    close.set_icon_name("window-close-symbolic");
    close.update_property(&[Property::Label("Close settings")]);
    close.set_tooltip_text(Some("Close settings"));
    close.connect_clicked(move |_| later(|s| s.ui.toggle_settings()));
    header.set_start_widget(Some(&title));
    header.set_end_widget(Some(&close));
    sheet.append(&header);
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    content.add_css_class("settings-content");
    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let row_label = gtk4::Label::builder().label("Clock").build();
    row_label.add_css_class("settings-row-label");
    row.append(&row_label);
    // GTK4 has no GtkRadioButton: check buttons with the `radio` style
    // class, grouped. Set the initial state before connecting `toggled`,
    // so the initial activation does not re-save the config.
    let clock_12h_radio = gtk4::CheckButton::builder().label("12-hour").build();
    clock_12h_radio.add_css_class("radio");
    let clock_24h_radio = gtk4::CheckButton::builder().label("24-hour").build();
    clock_24h_radio.add_css_class("radio");
    clock_24h_radio.set_group(Some(&clock_12h_radio));
    if clock_12h {
        clock_12h_radio.set_active(true);
    } else {
        clock_24h_radio.set_active(true);
    }
    clock_12h_radio.connect_toggled(move |r| {
        if r.is_active() {
            later(|s| s.ui.set_clock_format(true));
        }
    });
    clock_24h_radio.connect_toggled(move |r| {
        if r.is_active() {
            later(|s| s.ui.set_clock_format(false));
        }
    });
    row.append(&clock_12h_radio);
    row.append(&clock_24h_radio);
    content.append(&row);
    sheet.append(&content);
    let revealer = gtk4::Revealer::builder().child(&sheet).build();
    revealer.add_css_class("settings-revealer");
    revealer.set_transition_type(gtk4::RevealerTransitionType::SlideUp);
    revealer.set_transition_duration(200);
    revealer.set_reveal_child(false);
    revealer.set_visible(false);
    revealer.set_valign(gtk4::Align::End);
    revealer.set_halign(gtk4::Align::Fill);
    (revealer, clock_12h_radio, clock_24h_radio)
}
