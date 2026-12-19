//! Audio-sources widget: PipeWire input devices (microphones, line-in)
//! over `wpctl`/`pactl` — source list, default marker, per-source mute
//! toggle, and click-to-set-default. Degrades to an "unavailable" panel
//! when PipeWire/WirePlumber is not running.
//!
//! Threading follows D7: GTK is built and updated on the main loop
//! thread only; the background task (daemon's tokio runtime) talks to
//! PipeWire, publishes a `Snapshot`, and posts `post_refresh`.

mod actions;
mod core;
mod rows;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use gtk4::prelude::*;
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
    busy: bool,
    status: String,
}

/// User intent, sent from GTK signal handlers (main thread) to the
/// background task.
enum Action {
    Select { id: u32 },
    Mute { id: u32 },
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
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");
        content.add_css_class("audio-content");

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let title = gtk4::Label::new(Some("Audio"));
        title.add_css_class("audio-title");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_visible(self.main_view);
        header.append(&title);
        content.append(&header);

        // Source list (rebuilt only when it actually changes).
        // `vexpand` lets the list fill the middle of the main audio view;
        // `max_content_height` only caps the *natural* request, so in the
        // sidebar (which allocates natural height) the list stays compact
        // at 160px while the main view grows it to fill and scrolls as
        // needed.
        let list = gtk4::ListBox::new();
        list.add_css_class("audio-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_max_content_height(160);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        content.append(&scroll);

        // Status line.
        let status = gtk4::Label::builder().label("").build();
        status.add_css_class("dim-label");
        status.set_xalign(0.0);
        status.set_wrap(true);
        content.append(&status);

        let inner = self.inner.clone();
        let id = self.id();

        let list_weak = list.downgrade();
        let status_weak = status.downgrade();
        // Last rendered rows, for change detection (main thread only).
        let last_rendered = std::cell::RefCell::new(None::<(Vec<SourceInfo>, bool, bool)>);

        host.register(
            id,
            Box::new(move || {
                let Ok(snap) = inner.snapshot.read() else {
                    return;
                };
                if let Some(list) = list_weak.upgrade() {
                    list.set_sensitive(!snap.busy);
                    let rendered = (snap.sources.clone(), snap.available, snap.busy);
                    let changed = last_rendered.borrow().as_ref() != Some(&rendered);
                    if changed {
                        rows::rebuild_rows(&list, &snap.sources, snap.available, inner.clone());
                        *last_rendered.borrow_mut() = Some(rendered);
                    }
                }
                if let Some(status) = status_weak.upgrade() {
                    status.set_text(&snap.status);
                    status.set_visible(!snap.status.is_empty());
                }
            }),
        );
        content.upcast()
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
            let count = state.sources.len();
            snap.sources = state.sources;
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
}
