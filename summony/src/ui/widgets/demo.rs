//! Stub widget (D7): proves the framework end to end — a titled
//! collapsible panel whose content is updated by a background task on
//! the daemon's tokio runtime, never on the main thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gtk4::prelude::*;
use tokio_util::sync::CancellationToken;

use super::{TopBar, Widget, WidgetHost, post_refresh};

/// How often the demo panel refreshes.
const TICK: Duration = Duration::from_secs(1);

/// How long each demo "work" step takes: it runs on the runtime thread,
/// so a slow widget never blocks the main thread (D7).
const WORK: Duration = Duration::from_millis(250);

pub struct DemoWidget {
    inner: Arc<DemoInner>,
}

/// Shared state: the background task (Send + Sync) writes it, the panel
/// refresh closure (main thread only) reads it.
struct DemoInner {
    cancel: CancellationToken,
    ticks: AtomicU64,
}

impl DemoWidget {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(DemoInner {
                cancel: CancellationToken::new(),
                ticks: AtomicU64::new(0),
            }),
        }
    }
}

impl Widget for DemoWidget {
    fn id(&self) -> &'static str {
        "demo"
    }

    fn title(&self) -> &str {
        "Demo"
    }

    fn build(&self, host: &mut WidgetHost, _top_bar: &TopBar) -> gtk4::Widget {
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .build();
        content.add_css_class("widget-content");
        let note = gtk4::Label::builder()
            .label("Stub widget: updates arrive from a background task.")
            .build();
        note.add_css_class("dim-label");
        note.set_xalign(0.0);
        let ticks = gtk4::Label::builder().label("0 updates").build();
        ticks.add_css_class("dim-label");
        ticks.set_xalign(0.0);
        content.append(&note);
        content.append(&ticks);

        let ticks_weak = ticks.downgrade();
        let inner = self.inner.clone();
        host.register(
            self.id(),
            Box::new(move || {
                let Some(ticks) = ticks_weak.upgrade() else {
                    return;
                };
                let n = inner.ticks.load(Ordering::Relaxed);
                ticks.set_text(&format!("{n} updates"));
            }),
        );
        content.upcast()
    }

    fn start(&self, runtime: tokio::runtime::Handle) {
        let inner = self.inner.clone();
        let id = self.id();
        runtime.spawn(async move {
            let mut interval = tokio::time::interval(TICK);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = inner.cancel.cancelled() => break,
                    _ = interval.tick() => {
                        tokio::time::sleep(WORK).await;
                        inner.ticks.fetch_add(1, Ordering::Relaxed);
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
