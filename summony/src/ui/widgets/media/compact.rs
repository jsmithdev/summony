//! Compact media panel (D10): the sidebar view — player list, current
//! track, and transport controls.

use std::sync::Arc;

use gtk4::prelude::*;

use super::MediaWidget;
use super::Widget;
use super::WidgetHost;
use super::state::{Action, MediaInner};

/// Widgets the refresh closure needs to update.
pub(super) struct CompactView {
    pub(super) list: gtk4::ListBox,
    pub(super) title: gtk4::Label,
    pub(super) artist: gtk4::Label,
    pub(super) art: gtk4::Image,
    pub(super) prev: gtk4::Button,
    pub(super) pp: gtk4::Button,
    pub(super) next: gtk4::Button,
    pub(super) status: gtk4::Label,
}

/// Build the compact panel and register its refresh closure.
pub(super) fn build(widget: &MediaWidget, host: &mut WidgetHost) -> gtk4::Widget {
    let (content, view) = layout();
    wire_controls(&view, widget.inner.clone());
    super::compact_refresh::register(host, widget.id(), widget.inner.clone(), &view);
    content.upcast()
}

/// Build the compact-panel layout: player list, track line, transport
/// controls, and status.
fn layout() -> (gtk4::Box, CompactView) {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .build();
    content.add_css_class("widget-content");

    let list = gtk4::ListBox::new();
    list.add_css_class("media-list");
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_max_content_height(120);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    let track_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let art = gtk4::Image::new();
    art.set_pixel_size(48);
    let track_text = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(2)
        .build();
    let title = gtk4::Label::builder().label("").build();
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let artist = gtk4::Label::builder().label("").build();
    artist.add_css_class("dim-label");
    artist.set_xalign(0.0);
    artist.set_hexpand(true);
    artist.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    track_text.append(&title);
    track_text.append(&artist);
    track_box.append(&art);
    track_box.append(&track_text);
    content.append(&track_box);

    let controls = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .build();
    let prev = gtk4::Button::with_label("Prev");
    let pp = gtk4::Button::with_label("Play");
    let next = gtk4::Button::with_label("Next");
    prev.add_css_class("media-prev");
    pp.add_css_class("media-play");
    next.add_css_class("media-next");
    controls.append(&prev);
    controls.append(&pp);
    controls.append(&next);
    content.append(&controls);

    let status = gtk4::Label::builder().label("").build();
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);

    (
        content,
        CompactView {
            list,
            title,
            artist,
            art,
            prev,
            pp,
            next,
            status,
        },
    )
}

/// Connect the transport buttons to user intents.
fn wire_controls(view: &CompactView, inner: Arc<MediaInner>) {
    let inner_pp = inner.clone();
    view.pp.connect_clicked(move |_btn| {
        let _ = inner_pp.actions.send(Action::PlayPause);
    });
    let inner_next = inner.clone();
    view.next.connect_clicked(move |_btn| {
        let _ = inner_next.actions.send(Action::Next);
    });
    let inner_prev = inner.clone();
    view.prev.connect_clicked(move |_btn| {
        let _ = inner_prev.actions.send(Action::Previous);
    });
}
