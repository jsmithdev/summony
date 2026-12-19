//! UI controller: owns the launcher window layout and routes input,
//! search, and widget events to it.

mod actions;
mod clock;
mod close;
mod lifecycle;
mod search;
mod selection;
mod settings;
mod show;
mod sidebar;
mod topbar;
mod view;
mod views;

use std::sync::Arc;

use self::view::View;
use crate::config::{ConfigStore, Sidebar as SidebarSide};
use crate::engine::EngineHandle;
use crate::search::ResultsState;

use super::layout::{Layout, ShowTiming};
use super::widgets::{Sidebar, WidgetHost};

struct SearchController {
    engine: Arc<EngineHandle>,
    runtime: tokio::runtime::Handle,
    state: ResultsState,
    generation: u64,
    debounce: Option<glib::SourceId>,
    last_query: Option<String>,
}

pub struct UiController {
    app: gtk4::Application,
    layout: Option<Layout>,
    show_started: ShowTiming,
    search: SearchController,
    config: Arc<ConfigStore>,
    sidebar: Sidebar,
    widgets: WidgetHost,
    /// Refresh host for the main view's widgets (the Bluetooth, Wi-Fi,
    /// Media, and Audio views); kept separate from the sidebar's host so
    /// a sidebar rebuild (`Sidebar::rebuild` clears its host) does not
    /// wipe it.
    main_widgets: WidgetHost,
    sidebar_side: SidebarSide,
    enabled_widgets: Vec<String>,
    has_widgets: bool,
    sidebar_open: bool,
    /// 12 h (AM/PM) clock, mirrored from the config so the 1 s tick can
    /// read it without cloning the whole config.
    clock_12h: bool,
    /// Hyprland's workspaces (in-use numbers + focus) for the top-bar
    /// row; empty until the first poll succeeds.
    workspaces: Vec<crate::hyprland::Workspace>,
    /// The current main-area view (resting state).
    view: View,
    /// Monotonic id of the pending close animation; each `show()` or
    /// `hide()` supersedes the previous one, so a stale
    /// [`finish_close`](Self::finish_close) never hides a fresh window.
    close_id: u64,
}

impl UiController {
    /// Apply a pending widget refresh (D7); called from the main loop.
    pub(crate) fn refresh_widget(&mut self, id: &str) {
        self.widgets.refresh(id);
        self.main_widgets.refresh(id);
    }
}

pub(super) fn search_mode(text: &str) -> &'static str {
    match text.chars().next() {
        Some('/') => "Files",
        Some('@') => "Web",
        _ => "Apps",
    }
}

#[cfg(test)]
mod tests {
    use super::search_mode;

    #[test]
    fn search_mode_uses_existing_prefixes() {
        assert_eq!(search_mode(""), "Apps");
        assert_eq!(search_mode("firefox"), "Apps");
        assert_eq!(search_mode("/report"), "Files");
        assert_eq!(search_mode("@rust"), "Web");
    }
}
