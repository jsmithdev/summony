use gtk4::prelude::*;

/// Search-entry prefix hotkeys (C9), mirroring
/// `modron::query::DEFAULT_PREFIXES`: the typed prefix and the mode name
/// shown in the footer.
const PREFIX_HOTKEYS: [(&str, &str); 5] = [
    ("/", "Files"),
    ("@", "Web"),
    ("=", "Calculator"),
    (":", "Clipboard"),
    ("!", "Command"),
];

/// Present the search prefix hotkeys in a popover anchored to the
/// footer's mode label; it is informational, so it closes on the next
/// outside click (autohide).
pub fn show_hotkeys_popover(anchor: &gtk4::Widget) {
    let popover = gtk4::Popover::new();
    popover.set_has_arrow(false);
    popover.set_position(gtk4::PositionType::Top);
    popover.set_parent(anchor);
    popover.add_css_class("hotkeys-popover");
    let list = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(2)
        .build();
    list.add_css_class("hotkeys");
    for (prefix, name) in PREFIX_HOTKEYS {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        row.add_css_class("hotkeys-row");
        let key = gtk4::Label::builder().label(prefix).build();
        key.add_css_class("hotkey-key");
        let desc = gtk4::Label::builder().label(name).build();
        desc.add_css_class("hotkey-desc");
        desc.set_xalign(0.0);
        desc.set_hexpand(true);
        row.append(&key);
        row.append(&desc);
        list.append(&row);
    }
    popover.set_child(Some(&list));
    let popover_weak = popover.downgrade();
    popover.connect_closed(move |_| {
        if let Some(popover) = popover_weak.upgrade() {
            popover.unparent();
        }
    });
    popover.popup();
}
