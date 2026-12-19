use gtk4::prelude::*;
use tracing::info;

use crate::ui::iris::IrisWindow;
use crate::ui::with_state;

use super::ShowTiming;

/// Start the 1 s tick that re-renders the top-bar clock label.
pub(super) fn start_tick(clock: &gtk4::Label) -> glib::SourceId {
    let clock_weak = clock.downgrade();
    glib::timeout_add_local(crate::clock::TICK, move || {
        if let Some(label) = clock_weak.upgrade() {
            // Read the live format (12 h/24 h) from the controller; the
            // state is installed by the time the first tick fires.
            let twelve = with_state(|s| s.ui.clock_12h()).unwrap_or(true);
            label.set_text(&crate::clock::format_now(twelve));
        }
        glib::ControlFlow::Continue
    })
}

/// On map: grab the search entry and record the warm-show time.
pub(super) fn attach_map(window: &IrisWindow, entry: &gtk4::Entry, show_started: &ShowTiming) {
    let entry = entry.clone();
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
}
