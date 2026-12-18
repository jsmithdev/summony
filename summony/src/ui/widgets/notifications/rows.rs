//! History-row rendering (D11b): rebuilds the GTK rows (main thread
//! only).

use gtk4::prelude::*;

/// Rebuild the history rows (main thread only).
pub(super) fn rebuild_rows(list: &gtk4::ListBox, rows: &[(String, String, String)]) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if rows.is_empty() {
        let empty = gtk4::Label::new(Some("No notifications"));
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for (summary, app, time) in rows {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(1)
            .build();
        row.add_css_class("notif-row");
        let summary_label = gtk4::Label::new(Some(summary));
        summary_label.set_hexpand(true);
        summary_label.set_xalign(0.0);
        summary_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.append(&summary_label);
        let mut meta = app.clone();
        if !time.is_empty() {
            meta = format!("{app} · {time}");
        }
        if !meta.is_empty() {
            let meta_label = gtk4::Label::new(Some(&meta));
            meta_label.add_css_class("dim-label");
            meta_label.set_xalign(0.0);
            meta_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row.append(&meta_label);
        }
        list.append(&row);
    }
}
