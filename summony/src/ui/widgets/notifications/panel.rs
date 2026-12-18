//! Panel construction (D11b): builds the static GTK widgets for the
//! notifications panel (main thread only).

use gtk4::prelude::*;

/// The static GTK widgets of the notifications panel.
pub(super) struct Panel {
    pub(super) content: gtk4::Box,
    pub(super) status: gtk4::Label,
    pub(super) list: gtk4::ListBox,
    pub(super) dismiss_btn: gtk4::Button,
    pub(super) clear_btn: gtk4::Button,
}

/// Build the static panel widgets (main thread only).
pub(super) fn build_panel() -> Panel {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .build();
    content.add_css_class("widget-content");

    // Status line (daemon name + counts, or the unavailable reason).
    let status = gtk4::Label::builder().label("").build();
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);

    // History list (rebuilt only when it actually changes).
    let list = gtk4::ListBox::new();
    list.add_css_class("notif-list");
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_max_content_height(160);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    // Actions (dismiss works on any supported daemon; clearing the
    // history is dunst-only — mako has no such API, D11a).
    let actions_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .build();
    let dismiss_btn = gtk4::Button::with_label("Dismiss all");
    dismiss_btn.add_css_class("notif-dismiss");
    let clear_btn = gtk4::Button::with_label("Clear history");
    clear_btn.add_css_class("notif-clear");
    clear_btn.set_visible(false);
    actions_box.append(&dismiss_btn);
    actions_box.append(&clear_btn);
    content.append(&actions_box);

    Panel {
        content,
        status,
        list,
        dismiss_btn,
        clear_btn,
    }
}
