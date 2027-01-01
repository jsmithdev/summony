use std::time::Duration;

use gtk4::prelude::*;
use modron::EngineEvent;
use tracing::debug;

use crate::ui::results::ResultRow;
use crate::ui::with_state;

use super::UiController;
use super::search_mode;

const DEBOUNCE: Duration = Duration::from_millis(75);

/// The `/notif` prefix opens the notification-center view instead of
/// querying the engine (D17). Hardcoded: it is a view route, not a C9
/// query prefix, so it is not part of the engine's prefix map.
const NOTIF_PREFIX: &str = "/notif";

impl UiController {
    pub(crate) fn on_entry_changed(&mut self) {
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

    pub(super) fn run_pending_query(&mut self, force: bool) {
        self.cancel_debounce();
        let text = match self.layout.as_ref() {
            Some(layout) if layout.window.is_visible() => layout.search_entry.text().to_string(),
            _ => return,
        };
        // D17: `/notif` is a view route — open the notification-center
        // view and skip the engine. `last_query` stays untouched, so the
        // next real query runs normally. `open_notifications` is a no-op
        // when the window is hidden or the view is already showing.
        if text == NOTIF_PREFIX {
            self.open_notifications();
            return;
        }
        if !force && self.search.last_query.as_deref() == Some(text.as_str()) {
            return;
        }
        let Some(engine) = self.search.engine.engine() else {
            self.search.state.clear();
            self.set_searching(false);
            self.sync_model();
            return;
        };
        self.search.state.begin_query();
        self.set_searching(true);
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
            EngineEvent::Done => {
                self.search.state.done();
                self.set_searching(false);
            }
        }
        self.sync_model();
    }

    /// Dim the results area while a query is running, so partial results
    /// read as "loading" instead of a settled list.
    pub(super) fn set_searching(&self, on: bool) {
        if let Some(layout) = self.layout.as_ref() {
            if on {
                layout.results_area.add_css_class("searching");
            } else {
                layout.results_area.remove_css_class("searching");
            }
        }
    }

    pub(super) fn sync_model(&mut self) {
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

    pub(super) fn cancel_debounce(&mut self) {
        if let Some(source) = self.search.debounce.take() {
            source.remove();
        }
    }

    pub fn on_engine_ready(&mut self) {
        self.run_pending_query(true);
    }
}
