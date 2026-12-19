use std::time::Instant;

use gtk4::prelude::*;
use tracing::info;

use crate::ipc::protocol::Response;
use crate::ui::layout::{WINDOW_HEIGHT, build, window_width};

use super::UiController;
use super::view::View;

impl UiController {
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
}
