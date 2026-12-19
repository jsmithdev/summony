use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk4::gdk;
use gtk4::prelude::*;
use modron::{Action, EngineEvent, Item};
use tracing::{debug, info, warn};

use crate::config::{ConfigStore, Sidebar as SidebarSide};
use crate::engine::EngineHandle;
use crate::ipc::protocol::Response;
use crate::search::ResultsState;

use super::iris::REVEAL_MS;
use super::layout::{
    Layout, ShowTiming, WINDOW_HEIGHT, build, first_focusable, hide_when_closed, window_width,
};
use super::results::ResultRow;
use super::widgets::{Sidebar, TopBar, WidgetHost, resolve_widgets};
use super::with_state;

const DEBOUNCE: Duration = Duration::from_millis(75);

/// The main area's view: the apps search (first), then Bluetooth, Wi-Fi,
/// Media, and Audio, cycling with wraparound.
#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Apps,
    Bluetooth,
    Wifi,
    Media,
    Audio,
}

impl View {
    fn step(self, delta: i32) -> Self {
        match (self, delta.signum()) {
            (view, 0) => view,
            (Self::Apps, 1) => Self::Bluetooth,
            (Self::Bluetooth, 1) => Self::Wifi,
            (Self::Wifi, 1) => Self::Media,
            (Self::Media, 1) => Self::Audio,
            (Self::Audio, 1) => Self::Apps,
            (Self::Apps, -1) => Self::Audio,
            (Self::Bluetooth, -1) => Self::Apps,
            (Self::Wifi, -1) => Self::Bluetooth,
            (Self::Media, -1) => Self::Wifi,
            (Self::Audio, -1) => Self::Media,
            _ => self,
        }
    }
}

struct SearchController {
    engine: Arc<EngineHandle>,
    runtime: tokio::runtime::Handle,
    state: ResultsState,
    generation: u64,
    debounce: Option<glib::SourceId>,
    last_query: Option<String>,
}

pub struct UiController {
    app: gtk4::Application,
    layout: Option<Layout>,
    show_started: ShowTiming,
    search: SearchController,
    config: Arc<ConfigStore>,
    sidebar: Sidebar,
    widgets: WidgetHost,
    /// Refresh host for the main view's widgets (the Bluetooth, Wi-Fi,
    /// Media, and Audio views); kept separate from the sidebar's host so
    /// a sidebar rebuild (`Sidebar::rebuild` clears its host) does not
    /// wipe it.
    main_widgets: WidgetHost,
    sidebar_side: SidebarSide,
    enabled_widgets: Vec<String>,
    has_widgets: bool,
    sidebar_open: bool,
    /// 12 h (AM/PM) clock, mirrored from the config so the 1 s tick can
    /// read it without cloning the whole config.
    clock_12h: bool,
    /// Hyprland's workspaces (in-use numbers + focus) for the top-bar
    /// row; empty until the first poll succeeds.
    workspaces: Vec<crate::hyprland::Workspace>,
    /// The current main-area view (resting state).
    view: View,
    /// Monotonic id of the pending close animation; each `show()` or
    /// `hide()` supersedes the previous one, so a stale
    /// [`finish_close`](Self::finish_close) never hides a fresh window.
    close_id: u64,
}

impl UiController {
    pub fn new(
        app: &gtk4::Application,
        engine: Arc<EngineHandle>,
        runtime: tokio::runtime::Handle,
        config: Arc<ConfigStore>,
    ) -> Self {
        let show_started = Arc::new(std::sync::Mutex::new(None));
        let cfg = config.get();
        let has_widgets = !resolve_widgets(&cfg.enabled_widgets).is_empty();
        let mut widgets = WidgetHost::new();
        let mut main_widgets = WidgetHost::new();
        let mut sidebar = Sidebar::new();
        let layout = build(
            app,
            &show_started,
            &cfg,
            runtime.clone(),
            &mut widgets,
            &mut main_widgets,
            &mut sidebar,
        );
        Self {
            app: app.clone(),
            layout: Some(layout),
            show_started,
            search: SearchController {
                engine,
                runtime,
                state: ResultsState::new(),
                generation: 0,
                debounce: None,
                last_query: None,
            },
            config,
            sidebar,
            widgets,
            main_widgets,
            sidebar_side: cfg.sidebar,
            enabled_widgets: cfg.enabled_widgets,
            has_widgets,
            sidebar_open: false,
            clock_12h: cfg.clock_12h,
            workspaces: Vec::new(),
            view: View::Apps,
            close_id: 0,
        }
    }

    /// The clock format (12 h or 24 h), read by the layout's 1 s tick.
    pub(super) fn clock_12h(&self) -> bool {
        self.clock_12h
    }

    /// Update the workspace row from the Hyprland poller; no-op when the
    /// list is unchanged (the poller fires every ~750 ms).
    pub(crate) fn set_workspaces(&mut self, workspaces: Vec<crate::hyprland::Workspace>) {
        if self.workspaces == workspaces {
            return;
        }
        self.workspaces = workspaces;
        if let Some(layout) = self.layout.as_ref() {
            layout.render_workspaces(&self.workspaces);
        }
    }

    pub fn show(&mut self, t0: Instant) -> Response {
        // Supersede any pending close (hotkey pressed mid-close).
        self.close_id += 1;
        if self.layout.is_none() {
            info!("window was closed — recreating (cold show)");
            let cfg = self.config.get();
            self.layout = Some(build(
                &self.app,
                &self.show_started,
                &cfg,
                self.search.runtime.clone(),
                &mut self.widgets,
                &mut self.main_widgets,
                &mut self.sidebar,
            ));
        }
        *self.show_started.lock().unwrap_or_else(|p| p.into_inner()) = Some(t0);
        self.search.state.clear();
        self.search.last_query = None;
        self.sidebar_open = false;
        self.view = View::Apps;
        if let Some(layout) = self.layout.as_mut() {
            layout.search_entry.set_text("");
            layout.render_workspaces(&self.workspaces);
            // Reset the sidebar to closed for a fresh show (the window is
            // hidden, so no animation).
            layout.left_revealer.set_reveal_child(false);
            layout.left_revealer.set_visible(false);
            layout.right_revealer.set_reveal_child(false);
            layout.right_revealer.set_visible(false);
            // Reset to the search view for a fresh show (the window is
            // hidden, so no animation).
            layout.view_stack.set_visible_child_name("apps");
            layout
                .window
                .set_default_size(window_width(false), WINDOW_HEIGHT);
            // Camera-iris reveal: the scrim and the card open with the
            // same circle (same center, same radius — the screen's); the
            // first frame is drawn fully closed, then the clips grow
            // while the search entry settles.
            let started = Instant::now();
            layout.scrim.start_reveal(started);
            layout.window.start_reveal(started);
            layout.scrim.set_visible(true);
            layout.window.set_visible(true);
            layout.window.present();
            // The close animation keeps the window mapped, so a show that
            // interrupts a close never re-fires `connect_map` — grab the
            // entry here too (the map handler covers fresh shows).
            layout.search_entry.grab_focus();
        }
        self.sync_nav_hint();
        self.run_pending_query(true);
        Response::ok()
    }

    pub fn hide(&mut self) -> Response {
        self.cancel_debounce();
        self.begin_close();
        Response::ok()
    }

    /// Animate the card and scrim closed, then hide both windows.
    ///
    /// Each call supersedes the previous one (`close_id`), so a `show()`
    /// or a second `hide()` mid-animation cancels the pending hide. The
    /// windows stay mapped for the duration of the close — the iris
    /// shrinks and the scrim's circle closes with it.
    fn begin_close(&mut self) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() && !layout.scrim.is_visible() {
            return; // already hidden
        }
        self.close_id += 1;
        let id = self.close_id;
        let started = Instant::now();
        layout.window.start_close(started);
        layout.scrim.start_close(started);
        // The first animation tick lands ~16 ms in, so hide one frame
        // after the full duration: the closed frame (radius 0, nothing
        // drawn) must be up before the windows unmap.
        glib::timeout_add_local(Duration::from_millis((REVEAL_MS + 32) as u64), move || {
            let _ = with_state(|s| s.ui.finish_close(id));
            glib::ControlFlow::Break
        });
    }

    /// Hide the windows once the close animation has completed; stale ids
    /// (superseded by a newer show/close) are ignored.
    fn finish_close(&mut self, id: u64) {
        if id != self.close_id {
            return;
        }
        if let Some(layout) = self.layout.as_ref() {
            layout.window.set_visible(false);
            layout.scrim.set_visible(false);
        }
    }

    pub fn close(&mut self) -> Response {
        if let Some(layout) = self.layout.take() {
            layout.clock_source.remove();
            layout.bt.stop();
            layout.media.stop();
            layout.wifi.stop();
            layout.audio.stop();
            layout.window.destroy();
            // The scrim is a separate window — destroy it too, or a close
            // while it is up would leave the darkening on the desktop.
            layout.scrim.destroy();
            info!("window closed (daemon keeps running)");
        }
        self.sidebar.stop();
        self.widgets.clear();
        self.main_widgets.clear();
        self.cancel_debounce();
        self.search.state.clear();
        self.search.last_query = None;
        self.view = View::Apps;
        Response::ok()
    }

    pub(super) fn on_entry_changed(&mut self) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        layout
            .mode_label
            .set_text(search_mode(&layout.search_entry.text()));
        if !layout.window.is_visible() {
            return;
        }
        self.cancel_debounce();
        self.search.debounce = Some(glib::timeout_add_local(DEBOUNCE, move || {
            let _ = with_state(|s| s.ui.run_pending_query(false));
            glib::ControlFlow::Break
        }));
    }

    fn run_pending_query(&mut self, force: bool) {
        self.cancel_debounce();
        let text = match self.layout.as_ref() {
            Some(layout) if layout.window.is_visible() => layout.search_entry.text().to_string(),
            _ => return,
        };
        if !force && self.search.last_query.as_deref() == Some(text.as_str()) {
            return;
        }
        let Some(engine) = self.search.engine.engine() else {
            self.search.state.clear();
            self.sync_model();
            return;
        };
        self.search.state.begin_query();
        self.search.generation = self.search.generation.wrapping_add(1);
        let generation = self.search.generation;
        self.search.last_query = Some(text.clone());
        debug!(query = %text, generation, "running query");
        let runtime = self.search.runtime.clone();
        runtime.spawn(async move {
            let (_query, mut rx) = engine.query(&text);
            while let Some(event) = rx.recv().await {
                glib::MainContext::default().invoke(move || {
                    let _ = with_state(|s| s.ui.apply_event(generation, event));
                });
            }
        });
    }

    fn apply_event(&mut self, generation: u64, event: EngineEvent) {
        if generation != self.search.generation {
            return;
        }
        match event {
            EngineEvent::Batch { items, .. } => self.search.state.merge_batch(items),
            EngineEvent::Done => self.search.state.done(),
        }
        self.sync_model();
    }

    fn sync_model(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        let pos = self.search.state.selected_position();
        layout.model.remove_all();
        for item in self.search.state.items() {
            layout.model.append(&ResultRow::new(item));
        }
        if let Some(pos) = pos.filter(|_| layout.model.n_items() > 0) {
            layout
                .selection
                .set_selected(pos.min(layout.model.n_items() as usize - 1) as u32);
        }
    }

    pub(super) fn key_up(&mut self) {
        self.key_move(-1);
    }
    pub(super) fn key_down(&mut self) {
        self.key_move(1);
    }

    fn key_move(&mut self, delta: i32) {
        if self.view != View::Apps {
            return;
        }
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        if let Some(pos) = self.search.state.move_selection(delta) {
            layout.selection.set_selected(pos as u32);
        }
    }

    pub(super) fn activate_selected(&mut self) {
        let Some(item) = self.search.state.selected_item().cloned() else {
            return;
        };
        self.activate_item(&item);
    }

    pub(super) fn show_selected_actions(&self) {
        if self.view != View::Apps {
            return;
        }
        let Some(actions) = self
            .search
            .state
            .selected_item()
            .map(|item| item.extra_actions.clone())
            .filter(|actions| !actions.is_empty())
        else {
            return;
        };
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        super::results::show_actions_popover(&layout.search_entry.clone().upcast(), actions);
    }

    /// Show the search prefix hotkeys (C9) in a popover anchored to the
    /// footer's mode label; opened by clicking that label.
    pub(super) fn show_hotkeys(&self) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        super::layout::show_hotkeys_popover(&layout.mode_label.clone().upcast());
    }

    pub(super) fn activate_position(&mut self, pos: u32) {
        let Some(item) = self.search.state.items().get(pos as usize).cloned() else {
            return;
        };
        self.activate_item(&item);
    }

    fn activate_item(&mut self, item: &Item) {
        if let Some(engine) = self.search.engine.engine() {
            engine.record_activation(item);
        }
        match gdk::Display::default() {
            Some(display) => crate::actions::execute(&item.action, &display.clipboard()),
            None => warn!("no display — cannot execute action for {}", item.title),
        }
        debug!(title = %item.title, "item activated");
        self.reset_after_activation();
    }

    fn reset_after_activation(&mut self) {
        self.cancel_debounce();
        if let Some(layout) = self.layout.as_mut() {
            layout.search_entry.set_text("");
        }
        self.begin_close();
        self.search.state.clear();
        self.search.last_query = None;
        self.sync_model();
    }

    pub(super) fn refocus_entry(&mut self) {
        if self.view != View::Apps {
            return;
        }
        if let Some(layout) = self.layout.as_ref()
            && layout.window.is_visible()
            && !layout.search_entry.has_focus()
        {
            layout.search_entry.grab_focus();
            layout.search_entry.set_position(-1);
        }
    }

    /// Arrow key on the search entry (cursor at the dock-side edge):
    /// open the sidebar and move focus into
    /// the first focusable panel.
    pub(super) fn open_sidebar_and_focus_dock(&mut self) {
        if self.sidebar_side == SidebarSide::None || !self.has_widgets {
            return;
        }
        if !self.sidebar_open {
            self.sidebar_open = true;
            self.sync_sidebar();
        }
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let dock = match self.sidebar_side {
            SidebarSide::Left => &layout.left_dock,
            SidebarSide::Right => &layout.right_dock,
            SidebarSide::None => return,
        };
        if let Some(target) = first_focusable(&dock.clone().upcast()) {
            target.grab_focus();
        }
    }

    /// Arrow key inside the sidebar: close it and return focus to the
    /// search entry.
    pub(super) fn close_sidebar_and_focus_menu(&mut self) {
        if !self.sidebar_open {
            return;
        }
        self.sidebar_open = false;
        self.sync_sidebar();
        if let Some(layout) = self.layout.as_ref() {
            layout.search_entry.grab_focus();
            layout.search_entry.set_position(-1);
        }
    }

    /// Activate a secondary action from a result row's right-click menu
    /// (e.g. an app's "New Window"); closes the launcher like Enter.
    pub(super) fn activate_action(&mut self, action: &Action) {
        match gdk::Display::default() {
            Some(display) => crate::actions::execute(action, &display.clipboard()),
            None => warn!("no display — cannot execute action"),
        }
        self.reset_after_activation();
    }

    /// Ctrl+arrow cycles through all views, wrapping at either end.
    pub(super) fn nav_view(&mut self, delta: i32) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        let target = self.view.step(delta);
        if target == self.view {
            return;
        }
        self.view = target;
        self.start_view_transition(
            match target {
                View::Apps => "apps",
                View::Bluetooth => "bluetooth",
                View::Wifi => "wifi",
                View::Media => "media",
                View::Audio => "audio",
            },
            delta,
        );
    }

    /// The bottom-bar arrow-nav hint only applies to the search view
    /// (↑↓ moves the results selection); hide it in the other views.
    fn sync_nav_hint(&self) {
        if let Some(layout) = self.layout.as_ref() {
            layout.nav_hint.set_visible(self.view == View::Apps);
        }
    }

    /// Switch the stack's visible child; GtkStack runs the slide on the
    /// frame clock (a transform — no per-frame re-layout). The target
    /// child is already visible during the transition, so focus moves
    /// with it now.
    fn start_view_transition(&mut self, name: &'static str, delta: i32) {
        self.sync_nav_hint();
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        layout.view_stack.set_transition_type(if delta > 0 {
            gtk4::StackTransitionType::SlideLeft
        } else {
            gtk4::StackTransitionType::SlideRight
        });
        layout.view_stack.set_visible_child_name(name);
        let target = match name {
            "apps" => Some(layout.search_entry.clone().upcast()),
            "bluetooth" => first_focusable(&layout.bt_col.clone().upcast()),
            "wifi" => first_focusable(&layout.wifi_col.clone().upcast()),
            "media" => first_focusable(&layout.media_col.clone().upcast()),
            "audio" => first_focusable(&layout.audio_col.clone().upcast()),
            _ => None,
        };
        if let Some(f) = target {
            f.grab_focus();
        }
    }

    /// Sync the dock revealers + window width to the current sidebar state.
    fn sync_sidebar(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        let open = self.sidebar_open && self.sidebar_side != SidebarSide::None && self.has_widgets;
        self.sidebar_open = open;
        let left = open && self.sidebar_side == SidebarSide::Left;
        let right = open && self.sidebar_side == SidebarSide::Right;
        if left {
            layout.left_revealer.set_visible(true);
        }
        if right {
            layout.right_revealer.set_visible(true);
        }
        layout.left_revealer.set_reveal_child(left);
        layout.right_revealer.set_reveal_child(right);
        if !left {
            hide_when_closed(&layout.left_revealer);
        }
        if !right {
            hide_when_closed(&layout.right_revealer);
        }
        layout
            .window
            .set_default_size(window_width(open), WINDOW_HEIGHT);
    }

    fn cancel_debounce(&mut self) {
        if let Some(source) = self.search.debounce.take() {
            source.remove();
        }
    }

    pub fn on_engine_ready(&mut self) {
        self.run_pending_query(true);
    }

    /// Hot-reload hook (D7): rebuild the sidebar when its config changed;
    /// also re-renders the clock when `clock_12h` changed.
    pub fn on_config_reloaded(&mut self) {
        let cfg = self.config.get();
        let clock_changed = cfg.clock_12h != self.clock_12h;
        let sidebar_changed =
            cfg.sidebar != self.sidebar_side || cfg.enabled_widgets != self.enabled_widgets;
        if !clock_changed && !sidebar_changed {
            return;
        }
        if clock_changed {
            self.clock_12h = cfg.clock_12h;
            self.refresh_clock();
        }
        if sidebar_changed {
            self.sidebar_side = cfg.sidebar;
            self.enabled_widgets = cfg.enabled_widgets.clone();
            let enabled = resolve_widgets(&cfg.enabled_widgets);
            self.has_widgets = !enabled.is_empty();
            if let Some(layout) = self.layout.as_mut() {
                layout.side_cell.set(cfg.sidebar);
                let top_bar = TopBar {
                    bell: layout.bell.clone(),
                    bell_badge: layout.bell_badge.clone(),
                };
                self.sidebar.rebuild(
                    &layout.left_dock,
                    &layout.right_dock,
                    cfg.sidebar,
                    &enabled,
                    self.search.runtime.clone(),
                    &mut self.widgets,
                    &top_bar,
                );
                self.sync_sidebar();
            }
            info!(
                side = ?cfg.sidebar,
                widgets = ?cfg.enabled_widgets,
                "sidebar reloaded"
            );
        }
    }

    /// Re-render the top-bar clock label with the current format.
    fn refresh_clock(&mut self) {
        if let Some(layout) = self.layout.as_ref() {
            layout
                .clock_label
                .set_text(&crate::clock::format_now(self.clock_12h));
        }
    }

    /// Toggle the settings bottom sheet (gear button / close button).
    pub(super) fn toggle_settings(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        if layout.settings_revealer.is_child_revealed() {
            layout.settings_revealer.set_reveal_child(false);
            hide_when_closed(&layout.settings_revealer);
        } else {
            layout.settings_revealer.set_visible(true);
            layout.settings_revealer.set_reveal_child(true);
        }
    }

    /// Switch the clock format (12 h/24 h): persist it to the config file
    /// and live store, then sync the radios and the clock label.
    pub(super) fn set_clock_format(&mut self, twelve: bool) {
        if twelve == self.clock_12h {
            return;
        }
        self.clock_12h = twelve;
        let mut cfg = self.config.get();
        cfg.clock_12h = twelve;
        if let Err(e) = crate::config::Config::save(self.config.path(), &cfg) {
            warn!("failed to save clock format: {e}");
        }
        // The store matches the file, so the hot-reload watcher's reload
        // sees no change and does not re-enter this path.
        self.config.swap(cfg);
        self.sync_clock_radios(twelve);
        self.refresh_clock();
    }

    /// Activate the radio matching the current clock format. `set_active`
    /// is a no-op (no signal) when the radio is already active.
    fn sync_clock_radios(&mut self, twelve: bool) {
        if let Some(layout) = self.layout.as_ref() {
            if twelve {
                layout.clock_12h_radio.set_active(true);
            } else {
                layout.clock_24h_radio.set_active(true);
            }
        }
    }

    /// Apply a pending widget refresh (D7); called from the main loop.
    pub(super) fn refresh_widget(&mut self, id: &str) {
        self.widgets.refresh(id);
        self.main_widgets.refresh(id);
    }
}

fn search_mode(text: &str) -> &'static str {
    match text.chars().next() {
        Some('/') => "Files",
        Some('@') => "Web",
        _ => "Apps",
    }
}

#[cfg(test)]
mod tests {
    use super::{View, search_mode};

    #[test]
    fn view_navigation_wraps_in_both_directions() {
        assert_eq!(View::Apps.step(1), View::Bluetooth);
        assert_eq!(View::Bluetooth.step(1), View::Wifi);
        assert_eq!(View::Wifi.step(1), View::Media);
        assert_eq!(View::Media.step(1), View::Audio);
        assert_eq!(View::Audio.step(1), View::Apps);
        assert_eq!(View::Apps.step(-1), View::Audio);
        assert_eq!(View::Audio.step(-1), View::Media);
        assert_eq!(View::Media.step(-1), View::Wifi);
        assert_eq!(View::Wifi.step(-1), View::Bluetooth);
        assert_eq!(View::Bluetooth.step(-1), View::Apps);
    }

    #[test]
    fn search_mode_uses_existing_prefixes() {
        assert_eq!(search_mode(""), "Apps");
        assert_eq!(search_mode("firefox"), "Apps");
        assert_eq!(search_mode("/report"), "Files");
        assert_eq!(search_mode("@rust"), "Web");
    }
}
