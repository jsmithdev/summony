//! Source-row rendering: sorts the source list and rebuilds the GTK
//! rows (main thread only).

use std::sync::Arc;

use gtk4::prelude::*;

use super::core::SourceInfo;
use super::{Action, AudioInner};

/// Default first, then by name.
pub(super) fn sort_sources(sources: &mut [SourceInfo]) {
    sources.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// The row's secondary label: the most significant state.
pub(super) fn detail(src: &SourceInfo) -> String {
    if src.is_default {
        "Default".to_string()
    } else if src.muted {
        "Muted".to_string()
    } else {
        format!("Volume {}%", (src.volume * 100.0).round() as i32)
    }
}

/// Rebuild the source rows (main thread only).
pub(super) fn rebuild_rows(
    list: &gtk4::ListBox,
    sources: &[SourceInfo],
    available: bool,
    inner: Arc<AudioInner>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    let mut sources = sources.to_vec();
    sort_sources(&mut sources);
    if sources.is_empty() {
        let empty = gtk4::Label::new(Some(if available {
            "No audio sources found"
        } else {
            "Audio is unavailable"
        }));
        empty.add_css_class("dim-label");
        empty.add_css_class("audio-empty");
        empty.set_wrap(true);
        list.append(&empty);
        return;
    }
    for src in &sources {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(4)
            .build();
        row.add_css_class("flat");
        row.add_css_class("audio-row");

        // The row itself selects the source as the default input.
        let source_button = gtk4::Button::builder().build();
        source_button.add_css_class("flat");
        source_button.add_css_class("audio-source");
        source_button.set_hexpand(true);
        let hbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .build();
        let icon = gtk4::Image::from_icon_name("audio-input-microphone-symbolic");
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
        let detail = gtk4::Label::new(Some(&detail(src)));
        detail.set_xalign(0.0);
        detail.add_css_class("dim-label");
        detail.add_css_class("audio-detail");
        labels.append(&detail);
        hbox.append(&labels);
        source_button.set_child(Some(&hbox));

        let inner_select = inner.clone();
        let id = src.id;
        source_button.connect_clicked(move |_row| {
            let _ = inner_select.actions.send(Action::Select { id });
        });
        row.append(&source_button);

        // Mute toggle (the row's per-source action).
        let mute_button = gtk4::Button::from_icon_name(if src.muted {
            "audio-volume-muted-symbolic"
        } else {
            "audio-input-microphone-symbolic"
        });
        mute_button.add_css_class("flat");
        mute_button.add_css_class("audio-control");
        if src.muted {
            mute_button.add_css_class("audio-muted");
        }
        mute_button.set_tooltip_text(Some(if src.muted { "Unmute" } else { "Mute" }));
        let inner_mute = inner.clone();
        let mute_id = src.id;
        mute_button.connect_clicked(move |_| {
            let _ = inner_mute.actions.send(Action::Mute { id: mute_id });
        });
        row.append(&mute_button);
        list.append(&row);
    }
}
