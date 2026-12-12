//! Iris reveal: the launcher opens like a camera iris.
//!
//! GTK4's CSS has no `clip-path`, so the clip lives in the window's
//! snapshot: a rounded-rect clip whose square side is twice the radius —
//! a rounded square with radius = side/2 is a circle. The radius animates
//! from 0 to the window's half-diagonal, which includes the CSD shadow
//! area, so the shadow survives the reveal. The search entry settles from
//! a slight zoom via a CSS `transform` transition (transform is one of
//! the few properties GTK4's CSS can interpolate).

use std::time::{Duration, Instant};

use glib::prelude::*;
use glib::subclass::prelude::*;
use gtk4::prelude::*;

/// CSS class added to the window once the first frame of a reveal has
/// been drawn; arms the search entry's settle transition.
pub(super) const OPEN_CLASS: &str = "iris-open";

/// Reveal duration in ms; the entry's CSS transition matches it.
pub(super) const REVEAL_MS: u32 = 240;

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
            let full = (w * w + h * h).sqrt() / 2.0;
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

    /// Close the iris and animate it open over [`REVEAL_MS`].
    ///
    /// The window must be mapped (or mapped on the next frame): the first
    /// frame is drawn fully closed, then the clip radius grows while the
    /// search entry settles from its slight zoom.
    pub fn start_reveal(&self) {
        let imp = self.imp();
        imp.reveal_id.set(imp.reveal_id.get() + 1);
        let reveal_id = imp.reveal_id.get();
        imp.radius.set(0.0);
        // The entry must be at its zoomed scale for the first frame; the
        // open class (which starts the settle transition) lands on the
        // first tick, after that frame has been drawn.
        self.remove_css_class(OPEN_CLASS);
        let weak = self.downgrade();
        let mut t0: Option<Instant> = None;
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(win) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let imp = win.imp();
            if imp.reveal_id.get() != reveal_id {
                return glib::ControlFlow::Break; // superseded by a newer reveal
            }
            if imp.radius.get() == 0.0 {
                win.add_css_class(OPEN_CLASS);
            }
            let full = {
                let w = win.width() as f32;
                let h = win.height() as f32;
                (w * w + h * h).sqrt() / 2.0
            };
            let t0 = t0.get_or_insert(Instant::now());
            let p = (t0.elapsed().as_secs_f64() / (REVEAL_MS as f64 / 1000.0)).min(1.0);
            // Ease-out cubic: fast opening, gentle landing.
            let eased = (1.0 - (1.0 - p).powi(3)) as f32;
            imp.radius.set(full * eased);
            win.queue_draw();
            if p < 1.0 {
                glib::ControlFlow::Continue
            } else {
                imp.radius.set(f32::INFINITY); // no clip from here on
                glib::ControlFlow::Break
            }
        });
    }
}
