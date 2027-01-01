//! Sidebar widget framework (D7): a configurable dock of titled
//! collapsible panels, each backed by a widget from the registry.
//!
//! Threading model:
//! - `build`/`start`/`stop` run on the main loop thread (GTK objects are
//!   `!Send` and stay there).
//! - A widget's background work runs on the daemon's tokio runtime. It
//!   must never touch GTK objects; to push updates into the UI it posts
//!   [`post_refresh`], a `Send` closure that reaches the panel's refresh
//!   closure through the thread-local state (same pattern as the query
//!   flow). A slow widget therefore never blocks the main thread.

use std::collections::HashMap;
use std::sync::Arc;

use gtk4::prelude::*;
use tracing::warn;

use crate::config::Sidebar as SidebarSide;

use super::with_state;

mod audio;
mod bluetooth;
mod demo;
mod media;
mod notifications;
mod wifi;

/// Top-bar handles passed to widgets (D11b): a widget may update the top
/// bar (the notifications widget drives the bell and its unread badge).
#[derive(Clone)]
pub struct TopBar {
    pub bell: gtk4::Button,
    pub bell_badge: gtk4::Label,
}

/// A sidebar widget: a titled collapsible panel with optional background
/// work (D7).
pub trait Widget {
    fn id(&self) -> &'static str;
    fn title(&self) -> &str;
    /// Build the panel content (main thread) and register the panel's
    /// refresh closure with `host`; `top_bar` gives the widget access to
    /// the top-bar widgets (D11b).
    fn build(&self, host: &mut WidgetHost, top_bar: &TopBar) -> gtk4::Widget;
    /// Start background work (main thread; spawns on `runtime`).
    fn start(&self, runtime: tokio::runtime::Handle);
    /// Cancel background work (main thread).
    fn stop(&self);
}

/// Main-thread registry of per-widget refresh closures (D7).
///
/// Closures are `!Send` (they capture GTK widgets) and are only ever
/// called from the main loop thread, via `UiController::refresh_widget`.
#[derive(Default)]
pub struct WidgetHost {
    refresh: HashMap<&'static str, Box<dyn Fn() + 'static>>,
}

impl WidgetHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the refresh closure for widget `id` (replaces any previous one).
    pub fn register(&mut self, id: &'static str, f: Box<dyn Fn() + 'static>) {
        self.refresh.insert(id, f);
    }

    /// Apply the refresh closure for widget `id` (main thread only).
    pub fn refresh(&mut self, id: &str) {
        if let Some(f) = self.refresh.get(id) {
            f();
        }
    }

    /// Drop all refresh closures (window closed / sidebar rebuilt).
    pub fn clear(&mut self) {
        self.refresh.clear();
    }
}

/// Post a panel refresh for widget `id` to the main loop (any thread).
pub fn post_refresh(id: &'static str) {
    glib::MainContext::default().invoke(move || {
        let _ = with_state(|s| s.ui.refresh_widget(id));
    });
}

/// A widget factory: builds a fresh widget instance.
type WidgetFactory = fn() -> Arc<dyn Widget>;

/// The widget registry (D7): id → factory.
pub fn registry() -> Vec<(&'static str, WidgetFactory)> {
    vec![
        ("audio", || Arc::new(audio::AudioWidget::new())),
        ("bluetooth", || Arc::new(bluetooth::BtWidget::new())),
        ("demo", || Arc::new(demo::DemoWidget::new())),
        ("media", || Arc::new(media::MediaWidget::new())),
        ("notifications", || {
            Arc::new(notifications::NotifWidget::new())
        }),
        ("wifi", || Arc::new(wifi::WifiWidget::new())),
    ]
}

/// Create a fresh Bluetooth widget. The main Bluetooth view keeps its own
/// instance, independent of the sidebar's widget set (two instances may
/// poll BlueZ concurrently; the poll is read-only until the user acts).
pub fn bluetooth_widget() -> Arc<dyn Widget> {
    Arc::new(bluetooth::BtWidget::main_view())
}

/// Create the media main view, backed by the same MPRIS implementation.
pub fn media_widget() -> Arc<dyn Widget> {
    Arc::new(media::MediaWidget::main_view())
}

/// Create a fresh Wi-Fi widget for the main view, independent of the
/// sidebar's widget set (two instances may poll NM concurrently; the poll
/// is read-only until the user acts).
pub fn wifi_widget() -> Arc<dyn Widget> {
    Arc::new(wifi::WifiWidget::main_view())
}

/// Create a fresh audio-sources widget for the main view, independent of
/// the sidebar's widget set (two instances may poll PipeWire concurrently;
/// the poll is read-only until the user acts).
pub fn audio_widget() -> Arc<dyn Widget> {
    Arc::new(audio::AudioWidget::main_view())
}

/// Create a fresh notifications widget for the main view, independent of
/// the sidebar's widget set (two instances may poll the daemon concurrently;
/// the poll is read-only until the user acts).
pub fn notif_widget() -> Arc<dyn Widget> {
    Arc::new(notifications::NotifWidget::main_view())
}

/// Apply the configured notification-history retention cap (D15) to the
/// process-wide history store shared by every notif widget instance.
pub fn set_notif_history_cap(cap: usize) {
    notifications::set_history_cap(cap);
}

/// Resolve the configured widget ids against the registry: unknown ids
/// are dropped (logged), duplicates collapsed, config order preserved.
pub fn resolve_widgets(enabled: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for id in enabled {
        let Some(wid) = registry()
            .iter()
            .find_map(|(w, _)| (*w == id.as_str()).then_some(*w))
        else {
            warn!("unknown widget id {id:?} — skipping");
            continue;
        };
        if !out.contains(&wid) {
            out.push(wid);
        }
    }
    out
}

/// The sidebar dock (D7): one titled collapsible panel per enabled widget.
pub struct Sidebar {
    widgets: Vec<Arc<dyn Widget>>,
}

impl Sidebar {
    pub fn new() -> Self {
        Self {
            widgets: Vec::new(),
        }
    }

    /// (Re)build the dock: stop the old widgets, clear both docks, then add
    /// a panel for each enabled widget (resolved ids) on the configured side.
    /// Docks stay visible; their revealers (menu-button toggle) control display.
    // The arguments are the whole rebuild context (docks, config, runtime,
    // host, top bar) — grouping them would be more churn than it saves.
    #[allow(clippy::too_many_arguments)]
    pub fn rebuild(
        &mut self,
        left: &gtk4::Box,
        right: &gtk4::Box,
        side: SidebarSide,
        enabled: &[&'static str],
        runtime: tokio::runtime::Handle,
        host: &mut WidgetHost,
        top_bar: &TopBar,
    ) {
        self.stop();
        host.clear();
        clear_box(left);
        clear_box(right);
        let (dock, _) = match side {
            SidebarSide::Left => (left, right),
            SidebarSide::Right => (right, left),
            SidebarSide::None => return,
        };
        let registry = registry();
        for id in enabled {
            let Some((_, factory)) = registry.iter().find(|(w, _)| w == id) else {
                continue;
            };
            let widget = factory();
            let content = widget.build(host, top_bar);
            dock.append(&Self::panel(&widget, content));
            widget.start(runtime.clone());
            self.widgets.push(widget);
        }
    }

    fn panel(widget: &Arc<dyn Widget>, content: gtk4::Widget) -> gtk4::Expander {
        let expander = gtk4::Expander::new(Some(widget.title()));
        expander.add_css_class("widget-panel");
        expander.set_expanded(true);
        expander.set_child(Some(&content));
        expander
    }

    /// Stop all widget background work.
    pub fn stop(&mut self) {
        for w in &self.widgets {
            w.stop();
        }
        self.widgets.clear();
    }
}

/// Remove every child from a box (gtk4 0.11 has no `remove_all_children`).
fn clear_box(target: &gtk4::Box) {
    let mut child = target.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        target.remove(&c);
        child = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_contains_demo() {
        assert!(registry().iter().any(|(id, _)| *id == "demo"));
    }

    #[test]
    fn resolve_keeps_order_and_drops_unknown() {
        let enabled = vec!["demo".to_string(), "nope".to_string()];
        assert_eq!(resolve_widgets(&enabled), vec!["demo"]);
    }

    #[test]
    fn resolve_collapses_duplicates() {
        let enabled = vec!["demo".to_string(), "demo".to_string()];
        assert_eq!(resolve_widgets(&enabled), vec!["demo"]);
    }

    #[test]
    fn resolve_empty_is_empty() {
        assert!(resolve_widgets(&[]).is_empty());
    }

    #[test]
    fn host_register_refresh_clear() {
        let mut host = WidgetHost::new();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let calls_in = calls.clone();
        host.register("demo", Box::new(move || calls_in.set(calls_in.get() + 1)));
        host.refresh("demo");
        host.refresh("unknown");
        assert_eq!(calls.get(), 1);
        host.clear();
        host.refresh("demo");
        assert_eq!(calls.get(), 1);
    }
}
