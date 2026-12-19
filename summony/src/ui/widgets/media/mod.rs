//! Media widget (D10): MPRIS over session-bus D-Bus — player list,
//! current track + artist + art, and play/pause/next/prev controls.
//! Degrades to a "no players" panel when no MPRIS players are present.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! MPRIS players, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod compact;
mod compact_refresh;
mod main_parts;
mod main_refresh;
mod main_view;
mod mpris;
mod rows;
mod state;
mod task;

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{TopBar, Widget, WidgetHost};

/// How often the widget re-reads MPRIS state.
const POLL: Duration = Duration::from_secs(2);

pub struct MediaWidget {
    inner: Arc<state::MediaInner>,
    main_view: bool,
}

impl MediaWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(state::MediaInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(state::Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for MediaWidget {
    fn id(&self) -> &'static str {
        "media"
    }

    fn title(&self) -> &str {
        "Media"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        if self.main_view {
            return main_view::build(self, host);
        }
        compact::build(self, host)
    }

    fn start(&self, runtime: tokio::runtime::Handle) {
        task::spawn(self.inner.clone(), self.id(), runtime);
    }

    fn stop(&self) {
        self.inner.cancel.cancel();
    }
}
