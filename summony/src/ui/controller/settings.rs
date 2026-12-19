use gtk4::prelude::*;
use tracing::info;

use crate::ui::layout::hide_when_closed;
use crate::ui::widgets::{TopBar, resolve_widgets};

use super::UiController;

impl UiController {
    /// Hot-reload hook (D7): rebuild the sidebar when its config changed;
    /// also re-renders the clock when `clock_12h` changed.
    pub fn on_config_reloaded(&mut self) {
        let cfg = self.config.get();
        let clock_changed = cfg.clock_12h != self.clock_12h;
        let sidebar_changed =
            cfg.sidebar != self.sidebar_side || cfg.enabled_widgets != self.enabled_widgets;
        if !clock_changed && !sidebar_changed {
            return;
        }
        if clock_changed {
            self.clock_12h = cfg.clock_12h;
            self.refresh_clock();
        }
        if sidebar_changed {
            self.sidebar_side = cfg.sidebar;
            self.enabled_widgets = cfg.enabled_widgets.clone();
            let enabled = resolve_widgets(&cfg.enabled_widgets);
            self.has_widgets = !enabled.is_empty();
            if let Some(layout) = self.layout.as_mut() {
                layout.side_cell.set(cfg.sidebar);
                let top_bar = TopBar {
                    bell: layout.bell.clone(),
                    bell_badge: layout.bell_badge.clone(),
                };
                self.sidebar.rebuild(
                    &layout.left_dock,
                    &layout.right_dock,
                    cfg.sidebar,
                    &enabled,
                    self.search.runtime.clone(),
                    &mut self.widgets,
                    &top_bar,
                );
                self.sync_sidebar();
            }
            info!(
                side = ?cfg.sidebar,
                widgets = ?cfg.enabled_widgets,
                "sidebar reloaded"
            );
        }
    }

    /// Toggle the settings bottom sheet (gear button / close button).
    pub(crate) fn toggle_settings(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        if layout.settings_revealer.is_child_revealed() {
            layout.settings_revealer.set_reveal_child(false);
            hide_when_closed(&layout.settings_revealer);
        } else {
            layout.settings_revealer.set_visible(true);
            layout.settings_revealer.set_reveal_child(true);
        }
    }
}
