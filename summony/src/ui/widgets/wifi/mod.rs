//! Wi-Fi widget (D8): NetworkManager over system-bus D-Bus — radio
//! on/off, network list (signal strength, locked), current connection,
//! and connect with an inline password prompt. Degrades to an
//! "unavailable" panel when NetworkManager is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! NetworkManager, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod connect;
mod dbus;
mod iwd;
mod panel;
mod read;
mod refresh;
mod rows;
mod state;
mod task;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{TopBar, Widget, WidgetHost};

/// How often the widget re-reads NetworkManager state.
const POLL: Duration = Duration::from_secs(2);

/// UI-facing state: the last read NetworkManager state plus the
/// widget's own bookkeeping. The background task writes it, the panel
/// refresh closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    available: bool,
    backend: Option<Backend>,
    wireless_enabled: bool,
    current: Option<String>,
    networks: Vec<state::NetworkInfo>,
    /// SSID awaiting a password (the inline prompt is shown for it).
    selected: Option<String>,
    busy: bool,
    status: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    NetworkManager,
    Iwd,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    ToggleRadio { target: bool },
    Connect { ssid: Vec<u8>, psk: Option<String> },
}

pub struct WifiWidget {
    inner: Arc<WifiInner>,
    main_view: bool,
}

struct WifiInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl WifiWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(WifiInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for WifiWidget {
    fn id(&self) -> &'static str {
        "wifi"
    }

    fn title(&self) -> &str {
        "Wi-Fi"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        let panel = panel::build_panel(self.main_view);
        refresh::register_refresh(&panel, host, self.id(), self.inner.clone());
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
