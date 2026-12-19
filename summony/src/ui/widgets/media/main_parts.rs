//! Main-view building blocks (D10): the details column, transport
//! controls, status label, and player list.

use gtk4::prelude::*;

/// The right-hand details column: "Listening from" source, track
/// title, and artist.
pub(super) fn details_box() -> (gtk4::Box, gtk4::Label, gtk4::Label, gtk4::Label) {
    let details = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    details.set_hexpand(true);
    details.set_valign(gtk4::Align::Center);

    let source_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let listening = gtk4::Label::builder().label("Listening from").build();
    listening.add_css_class("dim-label");
    let source = gtk4::Label::builder().label("—").build();
    source.add_css_class("media-main-source");
    source.set_hexpand(true);
    source.set_xalign(0.0);
    source.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    source_row.append(&listening);
    source_row.append(&source);
    details.append(&source_row);

    let title = gtk4::Label::builder().label("No media players").build();
    title.add_css_class("media-main-track");
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_max_width_chars(26);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let artist = gtk4::Label::builder().label("").build();
    artist.add_css_class("media-main-artist");
    artist.set_xalign(0.0);
    artist.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    details.append(&title);
    details.append(&artist);

    (details, source, title, artist)
}

/// The transport controls row: prev, play/pause, next.
pub(super) fn controls_box() -> (gtk4::Box, gtk4::Button, gtk4::Button, gtk4::Button) {
    let controls = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .build();
    controls.set_halign(gtk4::Align::Center);
    controls.set_margin_top(10);
    let prev = gtk4::Button::builder()
        .icon_name("media-seek-backward-symbolic")
        .build();
    let play = gtk4::Button::builder()
        .icon_name("media-playback-start-symbolic")
        .build();
    let next = gtk4::Button::builder()
        .icon_name("media-seek-forward-symbolic")
        .build();
    for (button, css) in [
        (&prev, "media-main-prev"),
        (&play, "media-main-play"),
        (&next, "media-main-next"),
    ] {
        button.add_css_class("media-main-control");
        button.add_css_class(css);
    }
    controls.append(&prev);
    controls.append(&play);
    controls.append(&next);
    (controls, prev, play, next)
}

/// The status line under the transport controls.
pub(super) fn status_label() -> gtk4::Label {
    let status = gtk4::Label::builder().label("").build();
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    status
}

/// The player list at the bottom of the main view (display only;
/// selection happens in the compact view).
pub(super) fn append_player_list(content: &gtk4::Box) {
    let list = gtk4::ListBox::new();
    list.add_css_class("media-main-list");
    list.set_selection_mode(gtk4::SelectionMode::None);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_max_content_height(70);
    scroll.set_child(Some(&list));
    content.append(&scroll);
}
