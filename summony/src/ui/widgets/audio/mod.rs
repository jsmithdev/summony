//! PipeWire input and output devices, default selection, mute and session pins.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! PipeWire, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod core;
mod panel;
mod parse;
mod pins;
mod row;
mod rows;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::info;

use super::{TopBar, Widget, WidgetHost, post_refresh};
use core::SourceInfo;

/// How often the widget re-reads the audio state.
const POLL: Duration = Duration::from_secs(2);

/// UI-facing state: the last read audio state plus the widget's own
/// bookkeeping. The background task writes it, the panel refresh
/// closure (main thread) reads it.
#[derive(Default)]
struct Snapshot {
    available: bool,
    sources: Vec<SourceInfo>,
    sinks: Vec<SourceInfo>,
    busy: bool,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    Select { id: u32 },
    Mute { id: u32 },
    Pin { output: bool, name: String },
}

pub struct AudioWidget {
    inner: Arc<AudioInner>,
    main_view: bool,
}

struct AudioInner {
    cancel: CancellationToken,
    actions: mpsc::UnboundedSender<Action>,
    /// Taken once by the background task in `start`.
    actions_rx: Mutex<Option<mpsc::UnboundedReceiver<Action>>>,
    snapshot: RwLock<Snapshot>,
}

impl AudioWidget {
    pub fn new() -> Self {
        Self::with_main_view(false)
    }

    pub fn main_view() -> Self {
        Self::with_main_view(true)
    }

    fn with_main_view(main_view: bool) -> Self {
        let (actions, actions_rx) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(AudioInner {
                cancel: CancellationToken::new(),
                actions,
                actions_rx: Mutex::new(Some(actions_rx)),
                snapshot: RwLock::new(Snapshot::default()),
            }),
            main_view,
        }
    }
}

impl Widget for AudioWidget {
    fn id(&self) -> &'static str {
        "audio"
    }

    fn title(&self) -> &str {
        "Audio"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        panel::build(host, self.inner.clone(), self.main_view)
    }

    fn start(&self, runtime: tokio::runtime::Handle) {
        let inner = self.inner.clone();
        let id = self.id();
        runtime.spawn(async move {
            let Some(mut rx) = inner.actions_rx.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            let mut interval = tokio::time::interval(POLL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = inner.cancel.cancelled() => break,
                    _ = interval.tick() => {
                        poll(&inner).await;
                        post_refresh(id);
                    }
                    maybe_action = rx.recv() => {
                        let Some(action) = maybe_action else {
                            break;
                        };
                        actions::handle_action(&inner, action).await;
                        post_refresh(id);
                    }
                }
            }
        });
    }

    fn stop(&self) {
        self.inner.cancel.cancel();
    }
}

/// Re-read the audio state and publish a fresh snapshot.
async fn poll(inner: &AudioInner) {
    match core::read_state().await {
        Ok(state) => {
            let Ok(mut snap) = inner.snapshot.write() else {
                return;
            };
            let was_available = snap.available;
            snap.available = true;
            let count = state.sources.len() + state.sinks.len();
            snap.sources = state.sources;
            snap.sinks = state.sinks;
            if !was_available {
                snap.status.clear();
                info!(sources = count, "audio: PipeWire available");
            }
        }
        Err(reason) => set_unavailable(inner, reason),
    }
}

fn set_unavailable(inner: &AudioInner, reason: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = reason;
    snap.available = false;
    snap.sources.clear();
    snap.sinks.clear();
}
