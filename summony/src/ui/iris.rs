//! Iris reveal: the launcher opens like a camera iris.
//!
//! GTK4's CSS has no `clip-path`, so the clip lives in the window's
//! snapshot: a rounded-rect clip whose square side is twice the radius —
//! a rounded square with radius = side/2 is a circle. Backgrounds are drawn
//! by children so they are included in the clip. The search entry settles from
//! a slight zoom via a CSS `transform` transition (transform is one of
//! the few properties GTK4's CSS can interpolate).
//!
//! The same window subclass backs the fullscreen scrim behind the card.
//! Both windows animate the *same* circle — same center (the card is
//! screen-centered, the scrim spans the screen) and the same absolute
//! radius (the screen's half-diagonal) — so the card and the darkening
//! reveal as one. Closing is the time-reverse of opening:
//! [`IrisWindow::start_close`].

use std::time::{Duration, Instant};

use glib::prelude::*;
use glib::subclass::prelude::*;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;

/// CSS class added to the window once the first frame of a reveal has
/// been drawn; arms the search entry's settle transition.
pub(super) const OPEN_CLASS: &str = "iris-open";

/// Reveal duration in ms; the entry's CSS transition matches it.
pub(super) const REVEAL_MS: u32 = 360;

fn progress(elapsed: Duration) -> f32 {
    let progress = (elapsed.as_secs_f32() / (REVEAL_MS as f32 / 1000.0)).min(1.0);
    progress * progress * (3.0 - 2.0 * progress)
}

/// Embedded stylesheet for the reveal (D6 user theming does not exist yet).
fn css() -> String {
    format!(
        r#"
.summony-window .search-entry {{
    transform: scale(1.06);
    transition: transform {REVEAL_MS}ms cubic-bezier(0.33, 1, 0.68, 1);
}}
.summony-window.iris-open .search-entry {{
    transform: scale(1);
}}
"#
    )
}

/// Half-diagonal of the largest monitor's geometry: the radius at which
/// the iris covers the whole screen the launcher is on. It is the shared
/// reveal target for the card and the fullscreen scrim, and — unlike a
/// window's own allocation — it is known before the scrim's first map
/// (cold show). Taking the largest monitor guarantees the target is at
/// least the launcher's screen, so the reveal always covers it fully.
fn monitor_half_diagonal() -> f32 {
    let Some(display) = gtk4::gdk::Display::default() else {
        return 0.0;
    };
    let monitors = display.monitors();
    let mut max = 0.0f32;
    for i in 0..monitors.n_items() {
        let Some(monitor) = monitors
            .item(i)
            .and_then(|o| o.downcast::<gtk4::gdk::Monitor>().ok())
        else {
            continue;
        };
        let g = monitor.geometry();
        let (w, h) = (g.width() as f32, g.height() as f32);
        max = max.max((w * w + h * h).sqrt() / 2.0);
    }
    max
}

/// Install the reveal stylesheet on the default display.
pub fn install_css() {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(&css());
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

mod imp {
    use std::cell::Cell;

    use glib::subclass::prelude::*;
    use gtk4::Snapshot;
    use gtk4::graphene;
    use gtk4::gsk;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    pub struct IrisWindow {
        /// Current clip radius in px; `INFINITY` = no clip.
        pub radius: Cell<f32>,
        /// Monotonic id of the running reveal. A new reveal supersedes an
        /// old one; `glib::SourceId` is not `Clone`, so it cannot be
        /// stored and cancelled directly.
        pub reveal_id: Cell<u64>,
    }

    impl Default for IrisWindow {
        fn default() -> Self {
            Self {
                radius: Cell::new(f32::INFINITY),
                reveal_id: Cell::new(0),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for IrisWindow {
        const NAME: &'static str = "SummonyIrisWindow";
        type Type = super::IrisWindow;
        type ParentType = gtk4::Window;
    }

    impl ObjectImpl for IrisWindow {}

    impl WindowImpl for IrisWindow {}

    impl WidgetImpl for IrisWindow {
        fn snapshot(&self, snapshot: &Snapshot) {
            let r = self.radius.get();
            let w = self.obj().width() as f32;
            let h = self.obj().height() as f32;
            // Half-diagonal of the allocation: the CSD shadow is part of
            // the window allocation, so this keeps the shadow in the
            // reveal.
            let full = self.obj().full_radius();
            if r <= 0.0 {
                return; // iris fully closed: nothing to draw
            }
            if r >= full || full <= 0.0 {
                self.parent_snapshot(snapshot);
                return;
            }
            snapshot.save();
            let side = (r * 2.0).ceil();
            let rect = graphene::Rect::new((w - side) / 2.0, (h - side) / 2.0, side, side);
            // A rounded square with radius = side/2 is a circle.
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, r));
            self.parent_snapshot(snapshot);
            // restore() only unwinds a save(); the clip state must be
            // popped first, or GTK warns and to_node() force-clears it.
            snapshot.pop();
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    /// Launcher window whose rendering is clipped to a growing circle
    /// (camera-iris reveal) while opening.
    pub struct IrisWindow(ObjectSubclass<imp::IrisWindow>)
        @extends gtk4::Window, gtk4::Widget,
        @implements
            gtk4::Accessible,
            gtk4::Buildable,
            gtk4::ConstraintTarget,
            gtk4::Native,
            gtk4::Root,
            gtk4::ShortcutManager;
}

impl IrisWindow {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Half-diagonal of this window's allocation: the radius at which
    /// the iris covers the window (CSD shadow included).
    fn full_radius(&self) -> f32 {
        let w = self.width() as f32;
        let h = self.height() as f32;
        (w * w + h * h).sqrt() / 2.0
    }

    /// Close the iris and animate it open over [`REVEAL_MS`].
    ///
    /// The window must be mapped (or mapped on the next frame): the first
    /// frame is drawn fully closed, then the clip radius grows while the
    /// search entry settles from its slight zoom.
    pub fn start_reveal(&self, started: Instant) {
        let imp = self.imp();
        imp.reveal_id.set(imp.reveal_id.get() + 1);
        let reveal_id = imp.reveal_id.get();
        let from = if self.is_visible() {
            imp.radius.get()
        } else {
            0.0
        };
        imp.radius.set(from);
        // The entry must be at its zoomed scale for the first frame; the
        // open class (which starts the settle transition) lands on the
        // first tick, after that frame has been drawn.
        self.remove_css_class(OPEN_CLASS);
        self.queue_draw();
        let weak = self.downgrade();
        let mut first_tick = true;
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(win) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let imp = win.imp();
            if imp.reveal_id.get() != reveal_id {
                return glib::ControlFlow::Break; // superseded by a newer reveal
            }
            if first_tick {
                win.add_css_class(OPEN_CLASS);
                first_tick = false;
            }
            // The shared circle: at least this window's own
            // half-diagonal, and at least the screen's — so the card and
            // the fullscreen scrim reveal the same circle (same center,
            // same radius). Both animations tick in lockstep (started in
            // the same call, same duration and easing).
            let full = win.full_radius().max(monitor_half_diagonal());
            let from = if from.is_finite() { from } else { full };
            let eased = progress(started.elapsed());
            imp.radius.set(from + (full - from) * eased);
            win.queue_draw();
            if eased < 1.0 {
                glib::ControlFlow::Continue
            } else {
                imp.radius.set(f32::INFINITY); // no clip from here on
                glib::ControlFlow::Break
            }
        });
    }

    /// Animate the iris closed over [`REVEAL_MS`].
    ///
    /// The time-reverse of [`start_reveal`]: the clip radius shrinks with
    /// the same smooth easing and the search entry
    /// zooms back out through the same CSS transition. The caller hides
    /// the window once the animation completes; from the final tick on
    /// the window draws nothing (radius 0).
    pub fn start_close(&self, started: Instant) {
        let imp = self.imp();
        imp.reveal_id.set(imp.reveal_id.get() + 1);
        let reveal_id = imp.reveal_id.get();
        // Drop the open class so the entry's settle transition plays in
        // reverse (back to its zoomed scale).
        self.remove_css_class(OPEN_CLASS);
        // Start from the current radius (INFINITY = fully open) so a
        // close that interrupts a reveal shrinks from wherever the iris
        // is instead of jumping to full size.
        let from = imp.radius.get();
        let weak = self.downgrade();
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(win) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let imp = win.imp();
            if imp.reveal_id.get() != reveal_id {
                return glib::ControlFlow::Break; // superseded by a newer reveal/close
            }
            // The shared circle (see `start_reveal`): a close that
            // started fully open shrinks from the screen's radius.
            let full = win.full_radius().max(monitor_half_diagonal());
            let from = if from.is_finite() { from } else { full };
            let eased = progress(started.elapsed());
            imp.radius.set(from * (1.0 - eased));
            win.queue_draw();
            if eased < 1.0 {
                glib::ControlFlow::Continue
            } else {
                imp.radius.set(0.0); // fully closed: nothing to draw
                glib::ControlFlow::Break
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, REVEAL_MS, progress};

    #[test]
    fn easing_is_clamped_and_reversible() {
        assert_eq!(progress(Duration::ZERO), 0.0);
        assert_eq!(progress(Duration::from_millis(u64::from(REVEAL_MS))), 1.0);
        assert_eq!(progress(Duration::from_secs(2)), 1.0);
        for millis in [45, 90, 135] {
            let opening = progress(Duration::from_millis(millis));
            let closing = progress(Duration::from_millis(u64::from(REVEAL_MS) - millis));
            assert!((opening + closing - 1.0).abs() < 0.000_001);
        }
    }
}
