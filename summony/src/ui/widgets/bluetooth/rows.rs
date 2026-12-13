//! Device-row rendering (D9): sorts the device list and rebuilds the
//! GTK rows (main thread only).

use std::collections::HashSet;
use std::sync::Arc;

use gtk4::prelude::*;
use zbus::wire::OwnedObjectPath;

use super::adapter::DeviceInfo;
use super::{Action, BtInner};

/// Connected first, then paired, then by name (D9).
pub(super) fn sort_devices(devices: &mut [DeviceInfo], pinned: &HashSet<OwnedObjectPath>) {
    devices.sort_by(|a, b| {
        let a_pinned = pinned.contains(&a.path);
        let b_pinned = pinned.contains(&b.path);
        b_pinned
            .cmp(&a_pinned)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| b.connected.cmp(&a.connected))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Rebuild the device rows (main thread only).
pub(super) fn rebuild_rows(
    list: &gtk4::ListBox,
    devices: &[DeviceInfo],
    pinned: &HashSet<OwnedObjectPath>,
    available: bool,
    powered: bool,
    discovering: bool,
    inner: Arc<BtInner>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    let mut devices = devices.to_vec();
    sort_devices(&mut devices, pinned);
    if devices.is_empty() {
        let empty = gtk4::Label::new(Some(if !available {
            "Bluetooth is unavailable"
        } else if !powered {
            "Turn on Bluetooth to see devices"
        } else if discovering {
            "Looking for devices…"
        } else {
            "No devices found"
        }));
        empty.add_css_class("dim-label");
        empty.add_css_class("bluetooth-empty");
        empty.set_wrap(true);
        list.append(&empty);
        return;
    }
    let mut group = None;
    for dev in devices {
        if group != Some(dev.paired) {
            group = Some(dev.paired);
            let heading = gtk4::Label::new(Some(if dev.paired { "Paired" } else { "Available" }));
            heading.add_css_class("bluetooth-section");
            heading.set_xalign(0.0);
            list.append(&heading);
        }
        let name = dev.name.clone();
        let path = dev.path.clone();
        let connected = dev.connected;
        let paired = dev.paired;
        let trusted = dev.trusted;
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(4)
            .build();
        row.add_css_class("flat");
        row.add_css_class("bluetooth-row");
        let device_button = gtk4::Button::builder().build();
        device_button.add_css_class("flat");
        device_button.add_css_class("bluetooth-device");
        device_button.set_hexpand(true);
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .build();
        let icon_name = if dev.icon.ends_with("-symbolic") {
            dev.icon.clone()
        } else {
            format!("{}-symbolic", dev.icon)
        };
        let icon = gtk4::Image::from_icon_name(&icon_name);
        icon.add_css_class("bluetooth-icon");
        if connected {
            icon.add_css_class("bluetooth-connected");
        }
        hbox.append(&icon);
        let labels = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        labels.set_hexpand(true);
        let label = gtk4::Label::new(Some(&name));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        labels.append(&label);
        let detail = gtk4::Label::new(Some(if connected {
            "Connected"
        } else if paired {
            "Paired"
        } else {
            "Available"
        }));
        detail.set_xalign(0.0);
        detail.add_css_class("dim-label");
        detail.add_css_class("bluetooth-detail");
        labels.append(&detail);
        hbox.append(&labels);
        device_button.set_child(Some(&hbox));

        let inner = inner.clone();
        let inner_device = inner.clone();
        device_button.connect_clicked(move |_row| {
            let _ = inner_device
                .actions
                .send(Action::Device { path: path.clone() });
        });
        row.append(&device_button);

        if paired {
            let is_pinned = pinned.contains(&dev.path);
            let pin_button = gtk4::Button::from_icon_name("view-pin-symbolic");
            pin_button.add_css_class("flat");
            pin_button.add_css_class("bluetooth-control");
            if is_pinned {
                pin_button.add_css_class("bluetooth-pinned");
            }
            pin_button.set_tooltip_text(if is_pinned {
                Some("Unpin device")
            } else {
                Some("Pin device")
            });

            let inner_pin = inner.clone();
            let pin_path = dev.path.clone();
            pin_button.connect_clicked(move |_| {
                let _ = inner_pin.actions.send(Action::Pin {
                    path: pin_path.clone(),
                });
            });
            row.append(&pin_button);

            let menu_button = gtk4::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .build();
            menu_button.add_css_class("flat");
            menu_button.add_css_class("bluetooth-control");
            let popover = gtk4::Popover::new();
            let menu = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(2)
                .build();

            if trusted {
                let untrust = gtk4::Button::with_label("Untrust");
                untrust.add_css_class("flat");
                untrust.add_css_class("bluetooth-menu-item");
                let inner_untrust = inner.clone();
                let untrust_path = dev.path.clone();
                untrust.connect_clicked(move |_| {
                    let _ = inner_untrust.actions.send(Action::Untrust {
                        path: untrust_path.clone(),
                    });
                });
                menu.append(&untrust);
            }

            let forget = gtk4::Button::with_label("Forget");
            forget.add_css_class("flat");
            forget.add_css_class("bluetooth-menu-item");
            let inner_forget = inner.clone();
            let forget_path = dev.path.clone();
            forget.connect_clicked(move |_| {
                let _ = inner_forget.actions.send(Action::Forget {
                    path: forget_path.clone(),
                });
            });
            menu.append(&forget);
            popover.set_child(Some(&menu));
            menu_button.set_popover(Some(&popover));
            row.append(&menu_button);
        }
        list.append(&row);
    }
}
