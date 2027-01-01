use gtk4::prelude::*;

use crate::config::Config;
use crate::ui::later;
use crate::ui::widgets::{Sidebar, TopBar, WidgetHost, resolve_widgets};

use super::bottom_bar;
use super::clock;
use super::keys;
use super::middle;
use super::scrim;
use super::settings;
use super::sidebar_keys;
use super::top_bar;
use super::window;
use super::{Layout, ShowTiming};

pub fn build(
    app: &gtk4::Application,
    show_started: &ShowTiming,
    config: &Config,
    runtime: tokio::runtime::Handle,
    host: &mut WidgetHost,
    main_host: &mut WidgetHost,
    sidebar: &mut Sidebar,
) -> Layout {
    let enabled = resolve_widgets(&config.enabled_widgets);
    let (window, root) = window::build(app);
    let (top_bar, bell, bell_badge, clock, workspaces_row) =
        top_bar::build_top_bar(config.clock_12h);
    root.append(&top_bar);
    let top_bar_refs = TopBar {
        bell: bell.clone(),
        bell_badge: bell_badge.clone(),
    };

    let middle = middle::build(main_host, &top_bar_refs, &runtime);

    // Settings bottom sheet: an overlay child pinned to the bottom of the
    // main area, revealed by the gear in the bottom bar.
    let (settings_revealer, clock_12h_radio, clock_24h_radio) =
        settings::build_settings(config.clock_12h);
    let middle_overlay = gtk4::Overlay::builder().child(&middle.row).build();
    middle_overlay.set_vexpand(true);
    middle_overlay.add_overlay(&settings_revealer);
    root.append(&middle_overlay);

    let bottom_bar = bottom_bar::build_bottom_bar();
    root.append(&bottom_bar);

    window.set_child(Some(&root));

    // Sidebar (D7): panels for the enabled widgets on the configured side.
    sidebar.rebuild(
        &middle.left_dock,
        &middle.right_dock,
        config.sidebar,
        &enabled,
        runtime,
        host,
        &top_bar_refs,
    );

    window::init_layer_shell(&window);
    let scrim = scrim::build();

    keys::attach_window(&window);
    keys::attach_nav(&window);
    bell.connect_clicked(move |_| later(|s| s.ui.open_notifications()));
    let side_cell = sidebar_keys::attach(
        &middle.search_entry,
        &middle.left_revealer,
        &middle.right_revealer,
        config.sidebar,
    );

    let clock_source = clock::start_tick(&clock);
    clock::attach_map(&window, &middle.search_entry, show_started);

    Layout {
        window,
        scrim,
        bell,
        bell_badge,
        search_entry: middle.search_entry,
        model: middle.model,
        selection: middle.selection,
        clock_source,
        clock_label: clock.clone(),
        workspaces_row,
        settings_revealer,
        clock_12h_radio,
        clock_24h_radio,
        mode_label: middle.mode_label,
        results_area: middle.results_area,
        left_dock: middle.left_dock,
        right_dock: middle.right_dock,
        left_revealer: middle.left_revealer,
        right_revealer: middle.right_revealer,
        side_cell,
        view_stack: middle.views.stack,
        bt_col: middle.views.bt_col,
        bt: middle.views.bt,
        media_col: middle.views.media_col,
        media: middle.views.media,
        wifi_col: middle.views.wifi_col,
        wifi: middle.views.wifi,
        audio_col: middle.views.audio_col,
        audio: middle.views.audio,
        notif_col: middle.views.notif_col,
        notif: middle.views.notif,
    }
}
