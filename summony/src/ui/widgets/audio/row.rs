use std::sync::Arc;

use gtk4::prelude::*;

use super::core::SourceInfo;
use super::{Action, AudioInner, rows};

pub(super) fn build(
    src: &SourceInfo,
    output: bool,
    pinned: bool,
    inner: Arc<AudioInner>,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    row.add_css_class("flat");
    row.add_css_class("audio-row");

    let source_button = gtk4::Button::new();
    source_button.add_css_class("flat");
    source_button.add_css_class("audio-source");
    source_button.set_hexpand(true);
    let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let icon = gtk4::Image::from_icon_name(if output {
        "audio-speakers-symbolic"
    } else {
        "audio-input-microphone-symbolic"
    });
    icon.add_css_class("audio-icon");
    if src.is_default {
        icon.add_css_class("audio-default");
    }
    hbox.append(&icon);
    let labels = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    labels.set_hexpand(true);
    let label = gtk4::Label::new(Some(&src.name));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    labels.append(&label);
    let detail = gtk4::Label::new(Some(&rows::detail(src)));
    detail.set_xalign(0.0);
    detail.add_css_class("dim-label");
    detail.add_css_class("audio-detail");
    labels.append(&detail);
    hbox.append(&labels);
    source_button.set_child(Some(&hbox));
    let inner_select = inner.clone();
    let id = src.id;
    source_button.connect_clicked(move |_| {
        let _ = inner_select.actions.send(Action::Select { id });
    });
    row.append(&source_button);

    let pin_button = gtk4::Button::from_icon_name("view-pin-symbolic");
    pin_button.add_css_class("flat");
    pin_button.add_css_class("audio-control");
    if pinned {
        pin_button.add_css_class("audio-pinned");
    }
    pin_button.set_tooltip_text(Some(if pinned { "Unpin device" } else { "Pin device" }));
    let inner_pin = inner.clone();
    let pin_name = src.name.clone();
    pin_button.connect_clicked(move |_| {
        let _ = inner_pin.actions.send(Action::Pin {
            output,
            name: pin_name.clone(),
        });
    });
    row.append(&pin_button);

    let mute_button = gtk4::Button::from_icon_name(if src.muted {
        "audio-volume-muted-symbolic"
    } else if output {
        "audio-volume-high-symbolic"
    } else {
        "audio-input-microphone-symbolic"
    });
    mute_button.add_css_class("flat");
    mute_button.add_css_class("audio-control");
    if src.muted {
        mute_button.add_css_class("audio-muted");
    }
    mute_button.set_tooltip_text(Some(if src.muted { "Unmute" } else { "Mute" }));
    mute_button.connect_clicked(move |_| {
        let _ = inner.actions.send(Action::Mute { id });
    });
    row.append(&mute_button);
    row
}
