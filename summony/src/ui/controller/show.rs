use std::time::Instant;

use gtk4::prelude::*;
use tracing::info;

use crate::ipc::protocol::{Response, ShowTarget};
use crate::ui::layout::{WINDOW_HEIGHT, build, first_focusable, window_width};

use super::UiController;
use super::view::View;

impl UiController {
    pub fn show(&mut self, t0: Instant) -> Response {
        self.show_target(t0, None)
    }

    pub fn show_target(&mut self, t0: Instant, target: Option<ShowTarget>) -> Response {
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
        self.view = View::from_show_target(target);
        if let Some(layout) = self.layout.as_mut() {
            let prefix = match target {
                Some(ShowTarget::Prefix { prefix }) => Some(prefix),
                _ => None,
            };
            layout
                .search_entry
                .set_text(&prefix.map(|p| p.to_string()).unwrap_or_default());
            layout.render_workspaces(&self.workspaces);
            // Reset the sidebar to closed for a fresh show (the window is
            // hidden, so no animation).
            layout.left_revealer.set_reveal_child(false);
            layout.left_revealer.set_visible(false);
            layout.right_revealer.set_reveal_child(false);
            layout.right_revealer.set_visible(false);
            // Reset to the search view for a fresh show (the window is
            // hidden, so no animation).
            let view_name = match self.view {
                View::Apps => "apps",
                View::Bluetooth => "bluetooth",
                View::Wifi => "wifi",
                View::Media => "media",
                View::Audio => "audio",
                View::Notif => "notif",
            };
            layout.view_stack.set_visible_child_name(view_name);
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
            let focus = match self.view {
                View::Apps => Some(layout.search_entry.clone().upcast()),
                View::Bluetooth => first_focusable(&layout.bt_col.clone().upcast()),
                View::Wifi => first_focusable(&layout.wifi_col.clone().upcast()),
                View::Media => first_focusable(&layout.media_col.clone().upcast()),
                View::Audio => first_focusable(&layout.audio_col.clone().upcast()),
                View::Notif => first_focusable(&layout.notif_col.clone().upcast()),
            };
            if let Some(focus) = focus {
                focus.grab_focus();
            }
            // Focusing an entry selects its text; typing would replace the prefix.
            layout.search_entry.set_position(-1);
        }
        self.run_pending_query(true);
        Response::ok()
    }

    pub fn hide(&mut self) -> Response {
        self.cancel_debounce();
        self.begin_close();
        Response::ok()
    }
}
