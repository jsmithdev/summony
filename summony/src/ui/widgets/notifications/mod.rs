//! Notifications widget (D11b): observes the user's notification daemon
//! on the session bus — dunst via its private `org.dunstproject.cmd0`
//! interface, mako via `fr.emersion.Mako` (D11a). The top-bar bell shows
//! the displayed-notification count; the panel lists history with
//! dismiss/clear actions. Degrades to an "unavailable" panel when no
//! supported daemon is running.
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
mod panel;
mod read;
mod refresh;
mod rows;
mod state;
mod task;

#[cfg(test)]
mod tests;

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
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    DismissAll,
    ClearHistory,
}

pub struct NotifWidget {
    inner: Arc<NotifInner>,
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
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(NotifInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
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
