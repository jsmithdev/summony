use gtk4::AccessibleRole;
use gtk4::accessible::Property;
use gtk4::prelude::*;

/// The top bar: Hyprland workspace row (start), clock (center),
/// notifications bell (end).
pub(super) fn build_top_bar(
    clock_12h: bool,
) -> (
    gtk4::CenterBox,
    gtk4::Button,
    gtk4::Label,
    gtk4::Label,
    gtk4::Box,
) {
    let top = gtk4::CenterBox::builder().build();
    top.add_css_class("top-bar");
    top.set_hexpand(true);
    // Hyprland workspace row: one compact button per in-use workspace
    // plus one empty slot. The scroller keeps long rows reachable.
    // Polled by the daemon (hidden on other compositors).
    let workspaces_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(4)
        .halign(gtk4::Align::Fill)
        .hexpand(true)
        .valign(gtk4::Align::Center)
        .build();
    workspaces_row.add_css_class("workspaces");
    let workspaces_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    workspaces_scroll.add_css_class("workspaces-scroll");
    workspaces_scroll.set_halign(gtk4::Align::Fill);
    workspaces_scroll.set_hexpand(true);
    workspaces_scroll.set_child(Some(&workspaces_row));
    workspaces_scroll.set_visible(crate::hyprland::is_hyprland());
    let clock = gtk4::Label::builder()
        .label(crate::clock::format_now(clock_12h))
        .build();
    clock.add_css_class("clock");
    // Tabular figures: the clock ticks every second, and proportional
    // digits would jitter the width as digits change.
    let attrs = gtk4::pango::AttrList::new();
    attrs.insert(gtk4::pango::AttrFontFeatures::new("tnum"));
    clock.set_attributes(Some(&attrs));
    clock.set_accessible_role(AccessibleRole::Time);
    clock.update_property(&[Property::Label("Clock")]);
    // Bell (D11b): icon + unread badge; hidden until the notifications
    // widget's first poll confirms a supported daemon.
    let bell = gtk4::Button::builder().build();
    bell.add_css_class("bell");
    bell.update_property(&[Property::Label("Notifications")]);
    bell.set_tooltip_text(Some("Notifications"));
    let bell_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(4)
        .build();
    let bell_icon = gtk4::Image::from_icon_name("preferences-system-notifications-symbolic");
    let bell_badge = gtk4::Label::builder().label("").build();
    bell_badge.add_css_class("bell-badge");
    bell_badge.set_visible(false);
    bell_box.append(&bell_icon);
    bell_box.append(&bell_badge);
    bell.set_child(Some(&bell_box));
    bell.set_visible(false);
    top.set_start_widget(Some(&workspaces_scroll));
    top.set_center_widget(Some(&clock));
    top.set_end_widget(Some(&bell));
    (top, bell, bell_badge, clock, workspaces_row)
}
