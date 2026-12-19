use gtk4::prelude::*;
use tracing::warn;

use super::UiController;

impl UiController {
    /// The clock format (12 h or 24 h), read by the layout's 1 s tick.
    pub(crate) fn clock_12h(&self) -> bool {
        self.clock_12h
    }

    /// Switch the clock format (12 h/24 h): persist it to the config file
    /// and live store, then sync the radios and the clock label.
    pub(crate) fn set_clock_format(&mut self, twelve: bool) {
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

    /// Re-render the top-bar clock label with the current format.
    pub(super) fn refresh_clock(&mut self) {
        if let Some(layout) = self.layout.as_ref() {
            layout
                .clock_label
                .set_text(&crate::clock::format_now(self.clock_12h));
        }
    }
}
