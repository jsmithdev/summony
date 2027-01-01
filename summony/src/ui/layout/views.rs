use std::sync::Arc;

use gtk4::accessible::Property;
use gtk4::prelude::*;

use crate::ui::widgets::{
    TopBar, Widget, WidgetHost, audio_widget, bluetooth_widget, media_widget, notif_widget,
    wifi_widget,
};

/// View-transition duration (ms) for the main-area GtkStack slide.
const VIEW_TRANSITION_MS: u32 = 250;

/// The main-area view stack and its widget columns.
pub(super) struct Views {
    pub(super) stack: gtk4::Stack,
    pub(super) bt_col: gtk4::Box,
    pub(super) bt: Arc<dyn Widget>,
    pub(super) media_col: gtk4::Box,
    pub(super) media: Arc<dyn Widget>,
    pub(super) wifi_col: gtk4::Box,
    pub(super) wifi: Arc<dyn Widget>,
    pub(super) audio_col: gtk4::Box,
    pub(super) audio: Arc<dyn Widget>,
    pub(super) notif_col: gtk4::Box,
    pub(super) notif: Arc<dyn Widget>,
}

/// Build the view stack: the search view (the first child, built by the
/// caller) plus the Bluetooth, Media, Wi-Fi, Audio, and Notifications
/// views. Each of the latter is a GtkStack child that slides over the
/// search view. The
/// stack keeps both children at full size and animates a transform, so
/// the slide never re-lays-out or clips the content. (The stack
/// requests the largest child's size; the window is fixed size, so that
/// is a non-issue.)
pub(super) fn build(
    main_col: &gtk4::Box,
    main_host: &mut WidgetHost,
    top_bar: &TopBar,
    runtime: &tokio::runtime::Handle,
) -> Views {
    let bt = bluetooth_widget();
    let bt_content = bt.build(main_host, top_bar);
    let bt_col = build_col(
        &bt_content,
        "Bluetooth",
        "ctrl+← back to search · ctrl+→ wifi",
    );
    bt.start(runtime.clone());
    let media = media_widget();
    let media_content = media.build(main_host, top_bar);
    let media_col = build_col(&media_content, "Media", "ctrl+← wifi · ctrl+→ audio");
    media.start(runtime.clone());
    let wifi = wifi_widget();
    let wifi_content = wifi.build(main_host, top_bar);
    let wifi_col = build_col(&wifi_content, "Wi-Fi", "ctrl+← bluetooth · ctrl+→ media");
    wifi.start(runtime.clone());
    let audio = audio_widget();
    let audio_content = audio.build(main_host, top_bar);
    let audio_col = build_col(
        &audio_content,
        "Audio",
        "ctrl+← media · ctrl+→ notifications",
    );
    audio.start(runtime.clone());
    let notif = notif_widget();
    let notif_content = notif.build(main_host, top_bar);
    let notif_col = build_col(
        &notif_content,
        "Notifications",
        "ctrl+← audio · ctrl+→ back to search",
    );
    notif.start(runtime.clone());
    let stack = gtk4::Stack::builder().build();
    stack.set_transition_type(gtk4::StackTransitionType::SlideLeft);
    stack.set_transition_duration(VIEW_TRANSITION_MS);
    stack.add_named(main_col, Some("apps"));
    stack.add_named(&bt_col, Some("bluetooth"));
    stack.add_named(&media_col, Some("media"));
    stack.add_named(&wifi_col, Some("wifi"));
    stack.add_named(&audio_col, Some("audio"));
    stack.add_named(&notif_col, Some("notif"));
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    Views {
        stack,
        bt_col,
        bt,
        media_col,
        media,
        wifi_col,
        wifi,
        audio_col,
        audio,
        notif_col,
        notif,
    }
}

/// A view column: the widget content above a key-hint footer naming the
/// view and its ctrl+arrow navigation.
fn build_col(content: &gtk4::Widget, mode: &str, hints: &str) -> gtk4::Box {
    let col = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    col.set_hexpand(true);
    col.set_vexpand(true);
    content.set_vexpand(true);
    col.append(content);
    let footer = gtk4::CenterBox::builder().build();
    footer.add_css_class("key-hints");
    let mode = gtk4::Label::builder().label(mode).build();
    mode.add_css_class("dim-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    let hints = gtk4::Label::builder().label(hints).build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    col.append(&footer);
    col
}
