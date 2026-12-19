//! Panel construction (D8): builds the static GTK widgets for the Wi-Fi
//! panel (main thread only).

use gtk4::prelude::*;

/// The static GTK widgets of the Wi-Fi panel.
pub(super) struct Panel {
    pub(super) content: gtk4::Box,
    pub(super) radio: gtk4::Switch,
    pub(super) current: gtk4::Label,
    pub(super) list: gtk4::ListBox,
    pub(super) pass_row: gtk4::Box,
    pub(super) pass_entry: gtk4::Entry,
    pub(super) connect_btn: gtk4::Button,
    pub(super) status: gtk4::Label,
}

/// Build the static panel widgets (main thread only).
pub(super) fn build_panel(main_view: bool) -> Panel {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .build();
    content.add_css_class("widget-content");
    content.add_css_class("wifi-content");

    // Title (main view only; the sidebar expander provides its own).
    let title = gtk4::Label::new(Some("Wi-Fi"));
    title.add_css_class("wifi-title");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_visible(main_view);
    content.append(&title);

    // Radio row: a switch whose state is driven by the snapshot
    // (the handler only forwards intent, avoiding a feedback loop).
    let radio_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .build();
    radio_row.add_css_class("wifi-power");
    let radio = gtk4::Switch::new();
    radio.add_css_class("wifi-power-toggle");
    let radio_label = gtk4::Label::new(Some("Wi-Fi"));
    radio_row.append(&radio);
    radio_row.append(&radio_label);
    content.append(&radio_row);

    // Current connection.
    let current = gtk4::Label::builder().label("—").build();
    current.set_xalign(0.0);
    content.append(&current);

    // Network list (rebuilt only when it actually changes).
    let list = gtk4::ListBox::new();
    list.add_css_class("wifi-list");
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_max_content_height(160);
    // `vexpand` lets the list fill the main Wi-Fi view; `max_content_height`
    // only caps the natural request, so the sidebar stays compact at 160px.
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    // Inline password prompt (shown for a locked network).
    let pass_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(4)
        .build();
    let pass_entry = gtk4::Entry::new();
    pass_entry.add_css_class("wifi-password");
    pass_entry.set_visibility(false);
    pass_entry.set_placeholder_text(Some("Password (empty = open)"));
    pass_entry.set_hexpand(true);
    let connect_btn = gtk4::Button::with_label("Connect");
    connect_btn.add_css_class("wifi-connect");
    pass_row.append(&pass_entry);
    pass_row.append(&connect_btn);
    pass_row.set_visible(false);
    content.append(&pass_row);

    // Status line.
    let status = gtk4::Label::builder().label("").build();
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);

    Panel {
        content,
        radio,
        current,
        list,
        pass_row,
        pass_entry,
        connect_btn,
        status,
    }
}
