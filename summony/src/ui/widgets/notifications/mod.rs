//! Notifications widget (D11b, D14, D15, D16): observes the user's
//! notification daemon on the session bus — dunst via its private
//! `org.dunstproject.cmd0` interface, mako via `fr.emersion.Mako`
//! (D11a). The top-bar bell shows the displayed-notification count
//! (minus muted apps, D16); the panel lists history with dismiss/clear
//! actions; the notification-center view (D14) is a richer standalone
//! view with day grouping, expandable bodies, urgency accents,
//! search/filter, read/unread, keyboard navigation, and per-row actions
//! (D16: open link / copy text / dismiss / mute app, via the row menu
//! or a single-URL row click). History is persisted daemon-side in the
//! process-wide [`history`] store (D15), so it survives daemon restarts
//! and supports per-item dismissal. Degrades to an "unavailable" panel
//! when no supported daemon is running.
//!
//! Neither daemon exposes a usable change signal for observation (dunst's
//! `NotificationClosed` is emitted to the originating client only, mako's
//! `Notifications` property emits invalidation only), so state is polled.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! the daemon, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod dbus;
mod history;
mod main_refresh;
mod main_view;
mod menu;
mod muted;
mod panel;
mod read;
mod refresh;
mod rows;
mod state;
mod task;

#[cfg(test)]
mod tests;

// D15: the daemon applies the configured retention cap to the
// process-wide history store.
pub(crate) use history::set_cap as set_history_cap;

use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{TopBar, Widget, WidgetHost};

/// How often the widget re-reads the daemon's state.
const POLL: Duration = Duration::from_secs(2);

/// UI-facing state: the last read daemon state plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    backend: state::Backend,
    status: String,
    /// Merged daemon-side history (D15), newest first; refreshed only
    /// when the store's generation changes.
    history: Vec<state::Entry>,
    /// The store generation `history` was synced at.
    history_gen: u64,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    DismissAll,
    ClearHistory,
    /// Dismiss a single entry (D15): best-effort remote dismiss (mako)
    /// plus a local hide in the history store; works even with no
    /// daemon running.
    DismissEntry(state::Entry),
}

pub struct NotifWidget {
    inner: Arc<NotifInner>,
    main_view: bool,
}

struct NotifInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl NotifWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(NotifInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for NotifWidget {
    fn id(&self) -> &'static str {
        "notifications"
    }

    fn title(&self) -> &str {
        "Notifications"
    }

    fn build(&self, host: &mut WidgetHost, top_bar: &TopBar) -> gtk4::Widget {
        if self.main_view {
            return main_view::build(self, host);
        }
        let panel = panel::build_panel();
        refresh::register_refresh(&panel, host, self.id(), self.inner.clone(), top_bar);
        panel.content.upcast()
    }

    fn start(&self, runtime: tokio::runtime::Handle) {
        let inner = self.inner.clone();
        let id = self.id();
        runtime.spawn(task::run(inner, id));
    }

    fn stop(&self) {
        self.inner.cancel.cancel();
    }
}
