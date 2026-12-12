use std::sync::Arc;
use std::time::{Duration, Instant};

use elephant::{EngineEvent, Item};
use gtk4::gdk;
use gtk4::prelude::*;
use tracing::{debug, info, warn};

use crate::config::{ConfigStore, Sidebar as SidebarSide};
use crate::engine::EngineHandle;
use crate::ipc::protocol::Response;
use crate::search::ResultsState;

use super::layout::{
    Layout, ShowTiming, WINDOW_HEIGHT, build, first_focusable, hide_when_closed, window_width,
};
use super::results::ResultRow;
use super::widgets::{Sidebar, TopBar, WidgetHost, resolve_widgets};
use super::with_state;

const DEBOUNCE: Duration = Duration::from_millis(75);

/// View-transition duration in ms; kept short so the BT view's
/// re-layout during the slide (its allocation width changes each frame)
/// is imperceptible.
const VIEW_TRANSITION_MS: u32 = 250;

/// The main area's view: the apps search (first) or Bluetooth (second).
#[derive(Clone, Copy, PartialEq)]
enum View {
    Apps,
    Bluetooth,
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
    /// Refresh host for the main view's widgets (the Bluetooth view);
    /// kept separate from the sidebar's host so a sidebar rebuild
    /// (`Sidebar::rebuild` clears its host) does not wipe it.
    main_widgets: WidgetHost,
    sidebar_side: SidebarSide,
    enabled_widgets: Vec<String>,
    has_widgets: bool,
    sidebar_open: bool,
    /// The current main-area view (resting state, not in-flight).
    view: View,
    /// Generation of the in-flight view transition (None = none); nav
    /// keys are ignored while a transition runs.
    view_transition: Option<u64>,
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
            view: View::Apps,
            view_transition: None,
        }
    }

    pub fn show(&mut self, t0: Instant) -> Response {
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
        self.view_transition = None;
        if let Some(layout) = self.layout.as_mut() {
            layout.search_entry.set_text("");
            layout.de_name.set_text(&crate::desktop::detect());
            // Reset the sidebar to closed for a fresh show (the window is
            // hidden, so no animation).
            layout.left_revealer.set_reveal_child(false);
            layout.left_revealer.set_visible(false);
            layout.right_revealer.set_reveal_child(false);
            layout.right_revealer.set_visible(false);
            // Reset to the search view for a fresh show (the window is
            // hidden, so no animation); supersede any in-flight slide.
            layout.view_gen.set(layout.view_gen.get() + 1);
            layout.main_col.set_visible(true);
            layout.bt_col.set_visible(false);
            layout.bt_col.set_margin_start(0);
            layout
                .window
                .set_default_size(window_width(false), WINDOW_HEIGHT);
            layout.window.set_visible(true);
            layout.window.present();
            // Camera-iris reveal: the first frame is drawn fully closed,
            // then the clip grows while the search entry settles.
            layout.window.start_reveal();
        }
        self.run_pending_query(true);
        Response::ok()
    }

    pub fn hide(&mut self) -> Response {
        self.cancel_debounce();
        if let Some(layout) = self.layout.as_ref() {
            layout.window.set_visible(false);
        }
        Response::ok()
    }

    pub fn close(&mut self) -> Response {
        if let Some(layout) = self.layout.take() {
            layout.clock_source.remove();
            layout.bt.stop();
            layout.window.destroy();
            info!("window closed (daemon keeps running)");
        }
        self.sidebar.stop();
        self.widgets.clear();
        self.main_widgets.clear();
        self.cancel_debounce();
        self.search.state.clear();
        self.search.last_query = None;
        self.view = View::Apps;
        self.view_transition = None;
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
            layout.window.set_visible(false);
            layout.search_entry.set_text("");
        }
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

    /// Toggle the sidebar from the top-bar menu button.
    pub(super) fn toggle_sidebar(&mut self) {
        if self.sidebar_side == SidebarSide::None || !self.has_widgets {
            return;
        }
        self.sidebar_open = !self.sidebar_open;
        self.sync_sidebar();
    }

    /// Arrow key on the menu button: open the sidebar and move focus into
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

    /// Arrow key inside the sidebar: close it and return focus to the menu
    /// button.
    pub(super) fn close_sidebar_and_focus_menu(&mut self) {
        if !self.sidebar_open {
            return;
        }
        self.sidebar_open = false;
        self.sync_sidebar();
        if let Some(layout) = self.layout.as_ref() {
            layout.menu_button.grab_focus();
        }
    }

    /// Ctrl+arrow view navigation: +1 → Bluetooth, -1 → search. Ignored
    /// while a transition is in flight (no mid-slide reversal).
    pub(super) fn nav_view(&mut self, delta: i32) {
        if self.view_transition.is_some() {
            return;
        }
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        let target = match (self.view, delta > 0) {
            (View::Apps, true) => View::Bluetooth,
            (View::Bluetooth, false) => View::Apps,
            _ => return,
        };
        self.view = target;
        self.start_view_transition(target == View::Bluetooth);
    }

    /// Slide the Bluetooth view in (margin_start W→0) or out (0→W) over
    /// [`VIEW_TRANSITION_MS`], ease-out cubic (same tick structure as the
    /// iris reveal). The search view stays put underneath and is covered
    /// or revealed by the slide.
    fn start_view_transition(&mut self, to_bluetooth: bool) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let view_gen_id = {
            let g = layout.view_gen.get() + 1;
            layout.view_gen.set(g);
            g
        };
        self.view_transition = Some(view_gen_id);
        if to_bluetooth {
            // The search view stays visible underneath until the slide
            // covers it; the BT view starts off-screen right.
            layout.bt_col.set_visible(true);
            layout
                .bt_col
                .set_margin_start(layout.view_overlay.width().max(1));
        } else {
            // The search view is under the BT view; show it first so the
            // slide reveals it.
            layout.main_col.set_visible(true);
            layout.bt_col.set_margin_start(0);
        }
        let overlay_weak = layout.view_overlay.downgrade();
        let bt_weak = layout.bt_col.downgrade();
        let main_weak = layout.main_col.downgrade();
        let entry_weak = layout.search_entry.downgrade();
        let gen_cell = layout.view_gen.clone();
        let mut t0: Option<Instant> = None;
        let mut width: Option<i32> = None;
        // Tick every frame (like the iris reveal); the duration is the
        // animation length, not the tick interval.
        glib::timeout_add_local(Duration::from_millis(16), move || {
            if gen_cell.get() != view_gen_id {
                return glib::ControlFlow::Break; // superseded
            }
            let Some(bt) = bt_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // Read the overlay width on the first tick: the allocation is
            // fresh by then (it can lag a layout pass right after a
            // geometry change).
            let w = width.get_or_insert_with(|| {
                overlay_weak
                    .upgrade()
                    .map(|o| o.width().max(1))
                    .unwrap_or(window_width(false) - 32)
            });
            let t0 = t0.get_or_insert(Instant::now());
            let p = (t0.elapsed().as_secs_f64() / (VIEW_TRANSITION_MS as f64 / 1000.0)).min(1.0);
            // Ease-out cubic: fast start, gentle landing (matches the iris).
            let eased = (1.0 - (1.0 - p).powi(3)) as f32;
            let m = if to_bluetooth {
                ((1.0 - eased) * *w as f32) as i32
            } else {
                (eased * *w as f32) as i32
            };
            bt.set_margin_start(m);
            if p < 1.0 {
                return glib::ControlFlow::Continue;
            }
            if to_bluetooth {
                // A hidden entry must not be focusable or typeable.
                if let Some(main) = main_weak.upgrade() {
                    main.set_visible(false);
                }
                if let Some(f) = first_focusable(&bt.upcast()) {
                    f.grab_focus();
                }
            } else {
                bt.set_visible(false);
                if let Some(entry) = entry_weak.upgrade() {
                    entry.grab_focus();
                }
            }
            let _ = with_state(|s| s.ui.transition_done(view_gen_id));
            glib::ControlFlow::Break
        });
    }

    /// A view transition finished naturally; clear the in-flight marker.
    fn transition_done(&mut self, view_gen_id: u64) {
        if self.view_transition == Some(view_gen_id) {
            self.view_transition = None;
        }
    }

    /// Sync the dock revealers + window width to the current sidebar state.
    fn sync_sidebar(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        // The window width is about to change; supersede any in-flight
        // view transition and snap the BT view to its resting state so a
        // slide never runs against a moving width.
        layout.view_gen.set(layout.view_gen.get() + 1);
        self.view_transition = None;
        if self.view == View::Bluetooth {
            layout.main_col.set_visible(false);
            layout.bt_col.set_visible(true);
            layout.bt_col.set_margin_start(0);
        } else {
            layout.main_col.set_visible(true);
            layout.bt_col.set_visible(false);
            layout.bt_col.set_margin_start(0);
        }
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

    /// Hot-reload hook (D7): rebuild the sidebar when its config changed.
    pub fn on_config_reloaded(&mut self) {
        let cfg = self.config.get();
        if cfg.sidebar == self.sidebar_side && cfg.enabled_widgets == self.enabled_widgets {
            return;
        }
        self.sidebar_side = cfg.sidebar;
        self.enabled_widgets = cfg.enabled_widgets.clone();
        let enabled = resolve_widgets(&cfg.enabled_widgets);
        self.has_widgets = !enabled.is_empty();
        if let Some(layout) = self.layout.as_mut() {
            layout.side_cell.set(cfg.sidebar);
            layout
                .menu_button
                .set_visible(cfg.sidebar != SidebarSide::None && self.has_widgets);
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
    use super::search_mode;

    #[test]
    fn search_mode_uses_existing_prefixes() {
        assert_eq!(search_mode(""), "Apps");
        assert_eq!(search_mode("firefox"), "Apps");
        assert_eq!(search_mode("/report"), "Files");
        assert_eq!(search_mode("@rust"), "Web");
    }
}
