use std::cell::RefCell;
use std::sync::Arc;

use gtk4::prelude::*;

use super::{AudioInner, WidgetHost, pins, rows};

pub(super) fn build(
    host: &mut WidgetHost,
    inner: Arc<AudioInner>,
    main_view: bool,
) -> gtk4::Widget {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    content.add_css_class("widget-content");
    content.add_css_class("audio-content");

    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let title = gtk4::Label::new(Some("Audio"));
    title.add_css_class("audio-title");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_visible(main_view);
    header.append(&title);
    content.append(&header);

    let list = gtk4::ListBox::new();
    list.add_css_class("audio-list");
    list.set_selection_mode(gtk4::SelectionMode::None);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_max_content_height(160);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    let status = gtk4::Label::new(None);
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);

    let list_weak = list.downgrade();
    let status_weak = status.downgrade();
    let last_rendered = RefCell::new(None);
    host.register(
        "audio",
        Box::new(move || {
            let Ok(snap) = inner.snapshot.read() else {
                return;
            };
            if let Some(list) = list_weak.upgrade() {
                list.set_sensitive(!snap.busy);
                let pinned = pins::snapshot();
                let rendered = (
                    snap.sources.clone(),
                    snap.sinks.clone(),
                    pinned.clone(),
                    snap.available,
                    snap.busy,
                );
                if last_rendered.borrow().as_ref() != Some(&rendered) {
                    rows::rebuild_rows(
                        &list,
                        &snap.sources,
                        &snap.sinks,
                        &pinned,
                        snap.available,
                        inner.clone(),
                    );
                    *last_rendered.borrow_mut() = Some(rendered);
                }
            }
            if let Some(status) = status_weak.upgrade() {
                status.set_text(&snap.status);
                status.set_visible(!snap.status.is_empty());
            }
        }),
    );
    content.upcast()
}
