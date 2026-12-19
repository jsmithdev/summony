//! Rich media main view (D10): large art, track details, transport
//! controls, and the player list.

use std::sync::Arc;

use gtk4::prelude::*;

use super::MediaWidget;
use super::Widget;
use super::WidgetHost;
use super::state::{Action, MediaInner};

/// Widgets the refresh closure needs to update.
pub(super) struct MainView {
    pub(super) art: gtk4::Image,
    pub(super) source: gtk4::Label,
    pub(super) title: gtk4::Label,
    pub(super) artist: gtk4::Label,
    pub(super) prev: gtk4::Button,
    pub(super) play: gtk4::Button,
    pub(super) next: gtk4::Button,
    pub(super) status: gtk4::Label,
}

/// Build the main view and register its refresh closure.
pub(super) fn build(widget: &MediaWidget, host: &mut WidgetHost) -> gtk4::Widget {
    let (content, view) = layout();
    wire_controls(&view, widget.inner.clone());
    super::main_refresh::register(host, widget.id(), widget.inner.clone(), &view);
    content.upcast()
}

/// Build the main-view layout: header, art + track details, transport
/// controls, and the player list.
fn layout() -> (gtk4::Box, MainView) {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    content.add_css_class("widget-content");
    content.add_css_class("media-main");

    let header = gtk4::Label::builder().label("Media").build();
    header.add_css_class("media-main-title");
    header.set_xalign(0.0);
    content.append(&header);

    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(24)
        .build();
    body.set_vexpand(true);
    body.set_valign(gtk4::Align::Center);

    let art = gtk4::Image::new();
    art.set_pixel_size(220);
    art.add_css_class("media-main-art");
    art.set_icon_size(gtk4::IconSize::Large);
    art.set_icon_name(Some("audio-x-generic-symbolic"));
    art.set_valign(gtk4::Align::Center);
    body.append(&art);

    let (details, source, title, artist) = super::main_parts::details_box();
    let (controls, prev, play, next) = super::main_parts::controls_box();
    details.append(&controls);
    let status = super::main_parts::status_label();
    details.append(&status);
    body.append(&details);
    content.append(&body);
    super::main_parts::append_player_list(&content);

    (
        content,
        MainView {
            art,
            source,
            title,
            artist,
            prev,
            play,
            next,
            status,
        },
    )
}

/// Connect the transport buttons to user intents.
fn wire_controls(view: &MainView, inner: Arc<MediaInner>) {
    let inner_play = inner.clone();
    view.play.connect_clicked(move |_button| {
        let _ = inner_play.actions.send(Action::PlayPause);
    });
    let inner_next = inner.clone();
    view.next.connect_clicked(move |_button| {
        let _ = inner_next.actions.send(Action::Next);
    });
    let inner_prev = inner.clone();
    view.prev.connect_clicked(move |_button| {
        let _ = inner_prev.actions.send(Action::Previous);
    });
}
