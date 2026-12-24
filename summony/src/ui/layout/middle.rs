use gtk4::prelude::*;

use crate::ui::widgets::{TopBar, WidgetHost};

use super::dock;
use super::footer;
use super::search;
use super::views;

/// The middle row: [left dock] [view stack] [right dock], with the
/// search view (entry + results + footer) as the stack's first child.
pub(super) struct Middle {
    pub(super) row: gtk4::Box,
    pub(super) left_dock: gtk4::Box,
    pub(super) right_dock: gtk4::Box,
    pub(super) left_revealer: gtk4::Revealer,
    pub(super) right_revealer: gtk4::Revealer,
    pub(super) search_entry: gtk4::Entry,
    pub(super) results_area: gtk4::Box,
    pub(super) model: gtk4::gio::ListStore,
    pub(super) selection: gtk4::SingleSelection,
    pub(super) mode_label: gtk4::Label,
    pub(super) views: views::Views,
}

pub(super) fn build(
    main_host: &mut WidgetHost,
    top_bar: &TopBar,
    runtime: &tokio::runtime::Handle,
) -> Middle {
    // Middle row (D7): [left dock] [search + results + footer] [right dock].
    // Each dock sits in a revealer so the sidebar can be slid in/out.
    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .build();
    row.set_vexpand(true);
    let left_dock = dock::build_dock();
    let right_dock = dock::build_dock();
    let left_revealer = dock::build_revealer(&left_dock, gtk4::RevealerTransitionType::SlideRight);
    let right_revealer = dock::build_revealer(&right_dock, gtk4::RevealerTransitionType::SlideLeft);
    let main_col = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    main_col.set_hexpand(true);
    main_col.set_vexpand(true);
    let search_entry = search::build_search_entry();
    main_col.append(&search_entry);
    let (results_area, model, selection) = search::build_results();
    main_col.append(&results_area);
    let (footer, mode_label) = footer::build_footer();
    main_col.append(&footer);
    let views = views::build(&main_col, main_host, top_bar, runtime);
    row.append(&left_revealer);
    row.append(&views.stack);
    row.append(&right_revealer);
    Middle {
        row,
        left_dock,
        right_dock,
        left_revealer,
        right_revealer,
        search_entry,
        results_area,
        model,
        selection,
        mode_label,
        views,
    }
}
