use gtk4::AccessibleRole;
use gtk4::accessible::Property;
use gtk4::prelude::*;

use crate::ui::later;
use crate::ui::results::{ResultRow, build_factory};

pub(super) fn build_search_entry() -> gtk4::Entry {
    let entry = gtk4::Entry::builder()
        .placeholder_text("Search apps, files, commands…")
        .build();
    entry.add_css_class("search-entry");
    entry.set_icon_from_icon_name(
        gtk4::EntryIconPosition::Primary,
        Some("system-search-symbolic"),
    );
    entry.set_accessible_role(AccessibleRole::SearchBox);
    entry.update_property(&[Property::Label("Search")]);
    entry.connect_changed(move |_entry| later(|s| s.ui.on_entry_changed()));
    entry.connect_activate(move |_entry| later(|s| s.ui.activate_selected()));
    entry
}

pub(super) fn build_results() -> (gtk4::Box, gtk4::gio::ListStore, gtk4::SingleSelection) {
    let area = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    area.add_css_class("results-area");
    area.set_vexpand(true);
    let model = gtk4::gio::ListStore::builder()
        .item_type(ResultRow::static_type())
        .build();
    let selection = gtk4::SingleSelection::builder().model(&model).build();
    selection.set_autoselect(false);
    let results = gtk4::ListView::builder().model(&selection).build();
    results.add_css_class("results");
    results.set_accessible_role(AccessibleRole::List);
    results.update_property(&[Property::Label("Results")]);
    results.set_factory(Some(&build_factory()));
    results.connect_activate(move |_results, pos| later(move |s| s.ui.activate_position(pos)));
    let scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .child(&results)
        .build();
    area.append(&scroller);
    selection.connect_selection_changed(move |_selection, _previous, _new| {
        later(|s| s.ui.refocus_entry())
    });
    let empty = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    empty.add_css_class("empty-state");
    empty.set_valign(gtk4::Align::Center);
    empty.set_halign(gtk4::Align::Center);
    let icon = gtk4::Image::from_icon_name("system-search-symbolic");
    let label = gtk4::Label::builder().label("No results").build();
    label.add_css_class("dim-label");
    empty.append(&icon);
    empty.append(&label);
    area.append(&empty);
    model.connect_items_changed(move |model, _pos, _removed, _added| {
        empty.set_visible(model.n_items() == 0)
    });
    (area, model, selection)
}
