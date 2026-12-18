use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gtk4::AccessibleRole;
use gtk4::accessible::Property;
use gtk4::gdk;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use tracing::{info, warn};

use super::iris::IrisWindow;
use super::later;
use super::results::{ResultRow, build_factory};
use super::widgets::{
    Sidebar, TopBar, Widget, WidgetHost, bluetooth_widget, media_widget, resolve_widgets,
    wifi_widget,
};
use crate::config::{Config, Sidebar as SidebarSide};

const WINDOW_WIDTH: i32 = 680;
pub(super) const WINDOW_HEIGHT: i32 = 480;
const SIDEBAR_WIDTH: i32 = 260;

/// View-transition duration (ms) for the main-area GtkStack slide.
pub(super) const VIEW_TRANSITION_MS: u32 = 250;

/// Window width for the sidebar state (D7): the dock adds a fixed column
/// only while the sidebar is open.
pub(super) fn window_width(open: bool) -> i32 {
    if open {
        WINDOW_WIDTH + SIDEBAR_WIDTH
    } else {
        WINDOW_WIDTH
    }
}

/// The first focusable descendant of `w` (or `w` itself), in tree order.
/// Collapsed expanders are skipped so focus never lands on hidden content.
pub(super) fn first_focusable(w: &gtk4::Widget) -> Option<gtk4::Widget> {
    if w.can_focus() && w.is_visible() {
        return Some(w.clone());
    }
    if let Some(expander) = w.downcast_ref::<gtk4::Expander>()
        && !expander.is_expanded()
    {
        return None;
    }
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(f) = first_focusable(&c) {
            return Some(f);
        }
        child = c.next_sibling();
    }
    None
}

pub(super) type ShowTiming = Arc<Mutex<Option<Instant>>>;

pub(super) struct Layout {
    pub(super) window: IrisWindow,
    /// Fullscreen scrim behind the card (Material's "scrim"): a separate
    /// layer window (`top`, below the card's `overlay`) that darkens the
    /// desktop. It shares the card's iris reveal — the same circle, same
    /// center, same radius — and is hidden/shown with the card.
    pub(super) scrim: IrisWindow,
    pub(super) bell: gtk4::Button,
    pub(super) bell_badge: gtk4::Label,
    pub(super) search_entry: gtk4::Entry,
    pub(super) model: gtk4::gio::ListStore,
    pub(super) selection: gtk4::SingleSelection,
    pub(super) clock_source: glib::SourceId,
    /// The top-bar clock label (re-rendered on 1 s ticks and when the
    /// 12 h/24 h format changes).
    pub(super) clock_label: gtk4::Label,
    /// Hyprland workspace row: a flat number per in-use workspace plus
    /// one empty slot; hidden on other compositors.
    pub(super) workspaces_row: gtk4::Box,
    /// Settings bottom sheet (slides up from the bottom of the main area).
    pub(super) settings_revealer: gtk4::Revealer,
    /// 12 h/24 h clock radios inside the settings sheet (GTK4 has no
    /// RadioButton: these are check buttons with the `radio` style class).
    pub(super) clock_12h_radio: gtk4::CheckButton,
    pub(super) clock_24h_radio: gtk4::CheckButton,
    pub(super) mode_label: gtk4::Label,
    /// Arrow-nav hint centered in the bottom bar, to the left of the
    /// settings gear; shown only in the search view (↑↓ moves the
    /// results selection there).
    pub(super) nav_hint: gtk4::Label,
    pub(super) left_dock: gtk4::Box,
    pub(super) right_dock: gtk4::Box,
    pub(super) left_revealer: gtk4::Revealer,
    pub(super) right_revealer: gtk4::Revealer,
    /// Dock side as seen by the menu button's key controller; kept in
    /// sync on hot-reload so the right arrow opens the right dock.
    pub(super) side_cell: Rc<Cell<SidebarSide>>,
    /// Holds the search view and the Bluetooth view; GtkStack slides
    /// between them (transform-based, no per-frame re-layout).
    pub(super) view_stack: gtk4::Stack,
    /// Bluetooth view column (stack child "bluetooth").
    pub(super) bt_col: gtk4::Box,
    /// The main view's Bluetooth widget (its own instance, refreshed
    /// through the controller's `main_widgets` host).
    pub(super) bt: Arc<dyn Widget>,
    /// Media view column (stack child "media").
    pub(super) media_col: gtk4::Box,
    /// The main view's media widget, independent from the sidebar instance.
    pub(super) media: Arc<dyn Widget>,
    /// Wi-Fi view column (stack child "wifi").
    pub(super) wifi_col: gtk4::Box,
    /// The main view's Wi-Fi widget, independent from the sidebar instance.
    pub(super) wifi: Arc<dyn Widget>,
}

pub(super) fn build(
    app: &gtk4::Application,
    show_started: &ShowTiming,
    config: &Config,
    runtime: tokio::runtime::Handle,
    host: &mut WidgetHost,
    main_host: &mut WidgetHost,
    sidebar: &mut Sidebar,
) -> Layout {
    let enabled = resolve_widgets(&config.enabled_widgets);
    // IrisWindow clips its rendering to a growing circle on show (D6
    // theming does not exist yet, so the reveal is a one-off feature).
    let window = IrisWindow::new();
    window.set_title(Some("summony"));
    window.set_default_size(WINDOW_WIDTH, WINDOW_HEIGHT);
    window.set_resizable(false);
    window.add_css_class("summony-window");
    window.set_application(Some(app));
    let root = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    root.add_css_class("summony-card");

    let (top_bar, bell, bell_badge, clock, workspaces_row) = build_top_bar(config.clock_12h);
    root.append(&top_bar);
    let top_bar_refs = TopBar {
        bell: bell.clone(),
        bell_badge: bell_badge.clone(),
    };

    // Middle row (D7): [left dock] [search + results + footer] [right dock].
    // Each dock sits in a revealer so the sidebar can be slid in/out.
    let middle = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .build();
    middle.set_vexpand(true);
    let left_dock = build_dock();
    let right_dock = build_dock();
    let left_revealer = build_revealer(&left_dock, gtk4::RevealerTransitionType::SlideRight);
    let right_revealer = build_revealer(&right_dock, gtk4::RevealerTransitionType::SlideLeft);
    let main_col = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    main_col.set_hexpand(true);
    main_col.set_vexpand(true);
    let search_entry = build_search_entry();
    main_col.append(&search_entry);
    let (results_area, model, selection) = build_results();
    main_col.append(&results_area);
    let (footer, mode_label) = build_footer();
    main_col.append(&footer);

    // Bluetooth view (second view): a GtkStack child that slides over the
    // search view. The stack keeps both children at full size and animates
    // a transform, so the slide never re-lays-out or clips the content.
    // (The stack requests the largest child's size; the window is fixed
    // size, so that is a non-issue.)
    let bt = bluetooth_widget();
    let bt_content = bt.build(main_host, &top_bar_refs);
    let bt_col = build_bt_col(&bt_content);
    bt.start(runtime.clone());
    let media = media_widget();
    let media_content = media.build(main_host, &top_bar_refs);
    let media_col = build_media_col(&media_content);
    media.start(runtime.clone());
    let wifi = wifi_widget();
    let wifi_content = wifi.build(main_host, &top_bar_refs);
    let wifi_col = build_wifi_col(&wifi_content);
    wifi.start(runtime.clone());
    let view_stack = gtk4::Stack::builder().build();
    view_stack.set_transition_type(gtk4::StackTransitionType::SlideLeft);
    view_stack.set_transition_duration(VIEW_TRANSITION_MS);
    view_stack.add_named(&main_col, Some("apps"));
    view_stack.add_named(&bt_col, Some("bluetooth"));
    view_stack.add_named(&media_col, Some("media"));
    view_stack.add_named(&wifi_col, Some("wifi"));
    view_stack.set_hexpand(true);
    view_stack.set_vexpand(true);

    middle.append(&left_revealer);
    middle.append(&view_stack);
    middle.append(&right_revealer);

    // Settings bottom sheet: an overlay child pinned to the bottom of the
    // main area, revealed by the gear in the bottom bar.
    let (settings_revealer, clock_12h_radio, clock_24h_radio) = build_settings(config.clock_12h);
    let middle_overlay = gtk4::Overlay::builder().child(&middle).build();
    middle_overlay.set_vexpand(true);
    middle_overlay.add_overlay(&settings_revealer);
    root.append(&middle_overlay);

    // Bottom bar: the arrow-nav hint centered, the settings gear in the
    // bottom-right corner.
    let bottom_bar = gtk4::CenterBox::builder().build();
    bottom_bar.add_css_class("bottom-bar");
    let nav_hint = gtk4::Label::builder().label("↑↓ navigate").build();
    nav_hint.add_css_class("dim-label");
    nav_hint.update_property(&[Property::Label("Keyboard shortcuts")]);
    bottom_bar.set_center_widget(Some(&nav_hint));
    let settings_gear = gtk4::Button::builder().build();
    settings_gear.add_css_class("settings-gear");
    settings_gear.set_icon_name("emblem-system-symbolic");
    settings_gear.update_property(&[Property::Label("Settings")]);
    settings_gear.connect_clicked(move |_| later(|s| s.ui.toggle_settings()));
    bottom_bar.set_end_widget(Some(&settings_gear));
    root.append(&bottom_bar);

    window.set_child(Some(&root));

    // Sidebar (D7): panels for the enabled widgets on the configured side.
    sidebar.rebuild(
        &left_dock,
        &right_dock,
        config.sidebar,
        &enabled,
        runtime,
        host,
        &top_bar_refs,
    );

    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::OnDemand);
    NativeExt::realize(&window);
    if !window.is_layer_window() {
        warn!(
            "layer shell unavailable — window will not overlay (is a layer-shell compositor running?)"
        );
    }

    // Scrim: a fullscreen layer window below the card that darkens the
    // desktop. It reuses IrisWindow, so it opens/closes with the same
    // circle reveal (same center, same radius — the card is
    // screen-centered). KeyboardMode::None keeps it out of the focus
    // chain; the card keeps the keyboard.
    let scrim = IrisWindow::new();
    scrim.add_css_class("summony-scrim");
    // A window with no child draws nothing (GtkWindow only snapshots its
    // child), so the scrim carries an empty box even though it is just a
    // background.
    let scrim_background = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    scrim_background.add_css_class("summony-scrim-background");
    scrim.set_child(Some(&scrim_background));
    scrim.init_layer_shell();
    scrim.set_layer(Layer::Top);
    scrim.set_anchor(Edge::Top, true);
    scrim.set_anchor(Edge::Bottom, true);
    scrim.set_anchor(Edge::Left, true);
    scrim.set_anchor(Edge::Right, true);
    scrim.set_keyboard_mode(KeyboardMode::None);
    NativeExt::realize(&scrim);
    // Clicking the scrim (i.e. outside the card) dismisses the launcher.
    let scrim_click = gtk4::GestureClick::new();
    scrim_click.connect_released(move |_gesture, _n_press, _x, _y| {
        later(|s| {
            let _ = s.ui.hide();
        });
    });
    scrim.add_controller(scrim_click);
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| match keyval {
        gdk::Key::Escape => {
            later(|s| {
                let _ = s.ui.hide();
            });
            glib::Propagation::Stop
        }
        gdk::Key::Up => {
            later(|s| s.ui.key_up());
            glib::Propagation::Stop
        }
        gdk::Key::Down => {
            later(|s| s.ui.key_down());
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    window.add_controller(keys);

    // View navigation: Ctrl+arrow switches between the search view and
    // the Bluetooth view. The capture phase is required — the search
    // entry consumes plain Ctrl+arrow (word cursor) before bubble-phase
    // controllers would see it.
    let nav_keys = gtk4::EventControllerKey::new();
    nav_keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    nav_keys.connect_key_pressed(move |_ctrl, keyval, _code, state| {
        // Ctrl+arrow only: Ctrl+Shift+arrow must fall through to the
        // entry's word-selection behavior.
        if !state.contains(gdk::ModifierType::CONTROL_MASK)
            || state.contains(gdk::ModifierType::SHIFT_MASK)
        {
            return glib::Propagation::Proceed;
        }
        match keyval {
            gdk::Key::Right => {
                later(|s| s.ui.nav_view(1));
                glib::Propagation::Stop
            }
            gdk::Key::Left => {
                later(|s| s.ui.nav_view(-1));
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(nav_keys);

    // Sidebar keyboard: an arrow toward the dock opens it from the
    // search entry (with the cursor at the dock-side edge) and moves
    // focus into the first panel; an arrow back toward the main area
    // closes it from inside the dock. The entry's controller runs in
    // the capture phase so it can intercept the arrow before the entry
    // moves the cursor; key events bubble from the focus widget, so
    // widgets that consume arrows (e.g. the Wi-Fi password entry) keep
    // normal behavior.
    let side_cell = Rc::new(Cell::new(config.sidebar));
    {
        let side = side_cell.clone();
        let entry = search_entry.clone();
        let entry_for_keys = entry.clone();
        let entry_keys = gtk4::EventControllerKey::new();
        entry_keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        entry_keys.connect_key_pressed(move |_ctrl, keyval, _code, state| {
            if state.contains(gdk::ModifierType::CONTROL_MASK)
                && matches!(keyval, gdk::Key::Return | gdk::Key::KP_Enter)
            {
                later(|s| s.ui.show_selected_actions());
                return glib::Propagation::Stop;
            }
            let toward = match side.get() {
                SidebarSide::Left => gdk::Key::Left,
                SidebarSide::Right => gdk::Key::Right,
                SidebarSide::None => return glib::Propagation::Proceed,
            };
            if keyval != toward {
                return glib::Propagation::Proceed;
            }
            // Only at the dock-side edge of the text: Left with the
            // cursor at the start, Right with it at the end.
            let at_edge = if toward == gdk::Key::Left {
                entry_for_keys.position() == 0
            } else {
                entry_for_keys.position() >= entry_for_keys.text_length() as i32
            };
            if !at_edge {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.open_sidebar_and_focus_dock());
            glib::Propagation::Stop
        });
        entry.add_controller(entry_keys);
    }
    {
        let dock_keys = gtk4::EventControllerKey::new();
        dock_keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| {
            if keyval != gdk::Key::Right {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.close_sidebar_and_focus_menu());
            glib::Propagation::Stop
        });
        left_revealer.add_controller(dock_keys);
    }
    {
        let dock_keys = gtk4::EventControllerKey::new();
        dock_keys.connect_key_pressed(move |_ctrl, keyval, _code, _state| {
            if keyval != gdk::Key::Left {
                return glib::Propagation::Proceed;
            }
            later(|s| s.ui.close_sidebar_and_focus_menu());
            glib::Propagation::Stop
        });
        right_revealer.add_controller(dock_keys);
    }

    let clock_weak = clock.downgrade();
    let clock_source = glib::timeout_add_local(crate::clock::TICK, move || {
        if let Some(label) = clock_weak.upgrade() {
            // Read the live format (12 h/24 h) from the controller; the
            // state is installed by the time the first tick fires.
            let twelve = super::with_state(|s| s.ui.clock_12h()).unwrap_or(true);
            label.set_text(&crate::clock::format_now(twelve));
        }
        glib::ControlFlow::Continue
    });
    let entry = search_entry.clone();
    let timing = show_started.clone();
    window.connect_map(move |_w| {
        entry.grab_focus();
        let mut timing = timing.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(t0) = timing.take() {
            let elapsed = t0.elapsed();
            crate::sys::record_warm_show(elapsed);
            info!("window visible {:?} after show", elapsed);
        }
    });
    Layout {
        window,
        scrim,
        bell,
        bell_badge,
        search_entry,
        model,
        selection,
        clock_source,
        clock_label: clock.clone(),
        workspaces_row,
        settings_revealer,
        clock_12h_radio,
        clock_24h_radio,
        mode_label,
        nav_hint,
        left_dock,
        right_dock,
        left_revealer,
        right_revealer,
        side_cell,
        view_stack,
        bt_col,
        bt,
        media_col,
        media,
        wifi_col,
        wifi,
    }
}

/// A sidebar dock (D7); `Sidebar::rebuild` fills the active one. The
/// fixed width gives the slide animation a defined extent.
fn build_dock() -> gtk4::Box {
    let dock = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    dock.add_css_class("sidebar-dock");
    dock.set_size_request(SIDEBAR_WIDTH, -1);
    dock
}

/// A slide-in revealer around a sidebar dock: hidden until the menu
/// button reveals it. When the slide finishes closed the revealer is
/// hidden too (see [`hide_when_closed`]), so a closed dock takes no
/// layout space (no box spacing).
fn build_revealer(dock: &gtk4::Box, transition: gtk4::RevealerTransitionType) -> gtk4::Revealer {
    let revealer = gtk4::Revealer::builder().child(dock).build();
    revealer.add_css_class("sidebar-revealer");
    revealer.set_transition_type(transition);
    revealer.set_transition_duration(200);
    revealer.set_reveal_child(false);
    revealer.set_visible(false);
    revealer
}

/// Hide the revealer once the close slide has finished, so a closed dock
/// takes no layout space. The gtk4 0.11 bindings expose no
/// transition-completed signal, so this is a timed check (idempotent).
pub(super) fn hide_when_closed(revealer: &gtk4::Revealer) {
    let rev = revealer.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
        if !rev.is_child_revealed() {
            rev.set_visible(false);
        }
        glib::ControlFlow::Break
    });
}

fn build_top_bar(
    clock_12h: bool,
) -> (
    gtk4::CenterBox,
    gtk4::Button,
    gtk4::Label,
    gtk4::Label,
    gtk4::Box,
) {
    let top = gtk4::CenterBox::builder().build();
    top.add_css_class("top-bar");
    // Hyprland workspace row: a flat number per in-use workspace plus
    // one empty slot; clicking a number switches to that workspace.
    // The scrolled window keeps the row reachable when it overflows.
    // Pollled by the daemon (hidden on other compositors).
    let workspaces_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(2)
        .build();
    workspaces_row.add_css_class("workspaces");
    let workspaces_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    workspaces_scroll.set_child(Some(&workspaces_row));
    workspaces_scroll.set_visible(crate::hyprland::is_hyprland());
    let clock = gtk4::Label::builder()
        .label(crate::clock::format_now(clock_12h))
        .build();
    clock.add_css_class("clock");
    clock.set_accessible_role(gtk4::AccessibleRole::Time);
    clock.update_property(&[Property::Label("Clock")]);
    // Bell (D11b): icon + unread badge; hidden until the notifications
    // widget's first poll confirms a supported daemon.
    let bell = gtk4::Button::builder().build();
    bell.add_css_class("bell");
    bell.update_property(&[Property::Label("Notifications")]);
    let bell_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(4)
        .build();
    let bell_icon = gtk4::Image::from_icon_name("preferences-system-notifications-symbolic");
    bell_icon.set_pixel_size(16);
    let bell_badge = gtk4::Label::builder().label("").build();
    bell_badge.add_css_class("bell-badge");
    bell_badge.set_visible(false);
    bell_box.append(&bell_icon);
    bell_box.append(&bell_badge);
    bell.set_child(Some(&bell_box));
    bell.set_visible(false);
    top.set_start_widget(Some(&workspaces_scroll));
    top.set_center_widget(Some(&clock));
    top.set_end_widget(Some(&bell));
    (top, bell, bell_badge, clock, workspaces_row)
}

impl Layout {
    /// Render the workspace row: a flat number per in-use workspace
    /// (the focused one highlighted) plus one empty slot for the next
    /// workspace. Rebuilds the row on every call.
    pub(super) fn render_workspaces(&self, workspaces: &[crate::hyprland::Workspace]) {
        while let Some(child) = self.workspaces_row.first_child() {
            self.workspaces_row.remove(&child);
        }
        let in_use: Vec<&crate::hyprland::Workspace> =
            workspaces.iter().filter(|w| w.windows > 0).collect();
        for ws in &in_use {
            let button = gtk4::Button::with_label(&ws.id.to_string());
            button.add_css_class("workspace");
            if ws.focused {
                button.add_css_class("active");
            }
            let id = ws.id;
            button.connect_clicked(move |_| crate::hyprland::dispatch_workspace(id));
            self.workspaces_row.append(&button);
        }
        // The trailing empty slot: the next workspace to open (the
        // focused one when it is already empty).
        let next = in_use.iter().map(|w| w.id).max().unwrap_or(1) + 1;
        let focused_empty = workspaces
            .iter()
            .find(|w| w.focused)
            .is_some_and(|w| w.windows == 0);
        let target = workspaces
            .iter()
            .find(|w| w.focused && w.windows == 0)
            .map(|w| w.id)
            .unwrap_or(next);
        let empty = gtk4::Button::with_label("•");
        empty.add_css_class("workspace");
        empty.add_css_class("empty");
        if focused_empty {
            empty.add_css_class("active");
        }
        empty.connect_clicked(move |_| crate::hyprland::dispatch_workspace(target));
        self.workspaces_row.append(&empty);
    }
}

fn build_search_entry() -> gtk4::Entry {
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

fn build_results() -> (gtk4::Box, gtk4::gio::ListStore, gtk4::SingleSelection) {
    let area = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    area.set_vexpand(true);
    let model = gtk4::gio::ListStore::builder()
        .item_type(ResultRow::static_type())
        .build();
    let selection = gtk4::SingleSelection::builder().model(&model).build();
    selection.set_autoselect(false);
    let results = gtk4::ListView::builder().model(&selection).build();
    results.add_css_class("results");
    results.set_accessible_role(gtk4::AccessibleRole::List);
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
        .build();
    empty.add_css_class("empty-state");
    empty.set_valign(gtk4::Align::Center);
    empty.set_halign(gtk4::Align::Center);
    let label = gtk4::Label::builder().label("No results").build();
    label.add_css_class("dim-label");
    empty.append(&label);
    area.append(&empty);
    model.connect_items_changed(move |model, _pos, _removed, _added| {
        empty.set_visible(model.n_items() == 0)
    });
    (area, model, selection)
}

/// The Bluetooth view column.
fn build_bt_col(content: &gtk4::Widget) -> gtk4::Box {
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
    let mode = gtk4::Label::builder().label("Bluetooth").build();
    mode.add_css_class("dim-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    let hints = gtk4::Label::builder()
        .label("ctrl+← back to search · ctrl+→ wifi")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    col.append(&footer);
    col
}

/// The Media view column.
fn build_media_col(content: &gtk4::Widget) -> gtk4::Box {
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
    let mode = gtk4::Label::builder().label("Media").build();
    mode.add_css_class("dim-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    let hints = gtk4::Label::builder()
        .label("ctrl+← wifi · ctrl+→ back to search")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    col.append(&footer);
    col
}

/// The Wi-Fi view column.
fn build_wifi_col(content: &gtk4::Widget) -> gtk4::Box {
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
    let mode = gtk4::Label::builder().label("Wi-Fi").build();
    mode.add_css_class("dim-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    let hints = gtk4::Label::builder()
        .label("ctrl+← bluetooth · ctrl+→ media")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    col.append(&footer);
    col
}

/// The settings bottom sheet: a title row with a close button, and the
/// first setting — a radio pair for the 12 h/24 h clock format.
fn build_settings(clock_12h: bool) -> (gtk4::Revealer, gtk4::CheckButton, gtk4::CheckButton) {
    let sheet = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    sheet.add_css_class("settings-sheet");
    let header = gtk4::CenterBox::builder().build();
    let title = gtk4::Label::builder().label("Settings").build();
    title.add_css_class("settings-title");
    let close = gtk4::Button::builder().build();
    close.add_css_class("settings-close");
    close.set_icon_name("window-close-symbolic");
    close.update_property(&[Property::Label("Close settings")]);
    close.connect_clicked(move |_| later(|s| s.ui.toggle_settings()));
    header.set_start_widget(Some(&title));
    header.set_end_widget(Some(&close));
    sheet.append(&header);
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    content.add_css_class("settings-content");
    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let row_label = gtk4::Label::builder().label("Clock").build();
    row_label.add_css_class("settings-row-label");
    row.append(&row_label);
    // GTK4 has no GtkRadioButton: check buttons with the `radio` style
    // class, grouped. Set the initial state before connecting `toggled`,
    // so the initial activation does not re-save the config.
    let clock_12h_radio = gtk4::CheckButton::builder().label("12-hour").build();
    clock_12h_radio.add_css_class("radio");
    let clock_24h_radio = gtk4::CheckButton::builder().label("24-hour").build();
    clock_24h_radio.add_css_class("radio");
    clock_24h_radio.set_group(Some(&clock_12h_radio));
    if clock_12h {
        clock_12h_radio.set_active(true);
    } else {
        clock_24h_radio.set_active(true);
    }
    clock_12h_radio.connect_toggled(move |r| {
        if r.is_active() {
            later(|s| s.ui.set_clock_format(true));
        }
    });
    clock_24h_radio.connect_toggled(move |r| {
        if r.is_active() {
            later(|s| s.ui.set_clock_format(false));
        }
    });
    row.append(&clock_12h_radio);
    row.append(&clock_24h_radio);
    content.append(&row);
    sheet.append(&content);
    let revealer = gtk4::Revealer::builder().child(&sheet).build();
    revealer.add_css_class("settings-revealer");
    revealer.set_transition_type(gtk4::RevealerTransitionType::SlideUp);
    revealer.set_transition_duration(200);
    revealer.set_reveal_child(false);
    revealer.set_visible(false);
    revealer.set_valign(gtk4::Align::End);
    revealer.set_halign(gtk4::Align::Fill);
    (revealer, clock_12h_radio, clock_24h_radio)
}

fn build_footer() -> (gtk4::CenterBox, gtk4::Label) {
    let footer = gtk4::CenterBox::builder().build();
    footer.add_css_class("key-hints");
    let mode = gtk4::Label::builder().label("Apps").build();
    mode.add_css_class("dim-label");
    mode.add_css_class("mode-label");
    mode.set_xalign(0.0);
    mode.update_property(&[Property::Label("Search mode")]);
    // Clicking the mode name shows the search prefix hotkeys.
    let click = gtk4::GestureClick::new();
    click.connect_released(move |_gesture, _n_press, _x, _y| {
        later(|s| s.ui.show_hotkeys());
    });
    mode.add_controller(click);
    let hints = gtk4::Label::builder()
        .label("↵ select · ctrl+→ bluetooth/wifi/media · esc close")
        .build();
    hints.add_css_class("dim-label");
    hints.update_property(&[Property::Label("Keyboard shortcuts")]);
    footer.set_start_widget(Some(&mode));
    footer.set_center_widget(Some(&hints));
    (footer, mode)
}

/// Search-entry prefix hotkeys (C9), mirroring
/// `modron::query::DEFAULT_PREFIXES`: the typed prefix and the mode name
/// shown in the footer.
const PREFIX_HOTKEYS: [(&str, &str); 5] = [
    ("/", "Files"),
    ("@", "Web"),
    ("=", "Calculator"),
    (":", "Clipboard"),
    ("!", "Command"),
];

/// Present the search prefix hotkeys in a popover anchored to the
/// footer's mode label; it is informational, so it closes on the next
/// outside click (autohide).
pub(super) fn show_hotkeys_popover(anchor: &gtk4::Widget) {
    let popover = gtk4::Popover::new();
    popover.set_has_arrow(false);
    popover.set_position(gtk4::PositionType::Top);
    popover.set_parent(anchor);
    popover.add_css_class("hotkeys-popover");
    let list = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(2)
        .build();
    list.add_css_class("hotkeys");
    for (prefix, name) in PREFIX_HOTKEYS {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        row.add_css_class("hotkeys-row");
        let key = gtk4::Label::builder().label(prefix).build();
        key.add_css_class("hotkey-key");
        let desc = gtk4::Label::builder().label(name).build();
        desc.add_css_class("hotkey-desc");
        desc.set_xalign(0.0);
        desc.set_hexpand(true);
        row.append(&key);
        row.append(&desc);
        list.append(&row);
    }
    popover.set_child(Some(&list));
    let popover_weak = popover.downgrade();
    popover.connect_closed(move |_| {
        if let Some(popover) = popover_weak.upgrade() {
            popover.unparent();
        }
    });
    popover.popup();
}
