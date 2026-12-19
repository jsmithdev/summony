use std::time::{Duration, Instant};

use gtk4::prelude::*;

use crate::ui::iris::REVEAL_MS;
use crate::ui::with_state;

use super::UiController;

impl UiController {
    /// Animate the card and scrim closed, then hide both windows.
    ///
    /// Each call supersedes the previous one (`close_id`), so a `show()`
    /// or a second `hide()` mid-animation cancels the pending hide. The
    /// windows stay mapped for the duration of the close — the iris
    /// shrinks and the scrim's circle closes with it.
    pub(super) fn begin_close(&mut self) {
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
}
