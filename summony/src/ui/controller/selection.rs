use gtk4::gdk;
use gtk4::prelude::*;
use modron::Item;
use tracing::{debug, warn};

use super::UiController;
use super::view::View;

impl UiController {
    pub(crate) fn key_up(&mut self) {
        self.key_move(-1);
    }
    pub(crate) fn key_down(&mut self) {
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

    pub(crate) fn activate_selected(&mut self) {
        let Some(item) = self.search.state.selected_item().cloned() else {
            return;
        };
        self.activate_item(&item);
    }

    pub(crate) fn activate_position(&mut self, pos: u32) {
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

    pub(super) fn reset_after_activation(&mut self) {
        self.cancel_debounce();
        if let Some(layout) = self.layout.as_mut() {
            layout.search_entry.set_text("");
        }
        self.set_searching(false);
        self.begin_close();
        self.search.state.clear();
        self.search.last_query = None;
        self.sync_model();
    }
}
