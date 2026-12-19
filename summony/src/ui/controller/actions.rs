use gtk4::gdk;
use gtk4::prelude::*;
use modron::Action;
use tracing::warn;

use crate::ui::layout::show_hotkeys_popover;
use crate::ui::results::show_actions_popover;

use super::UiController;
use super::view::View;

impl UiController {
    pub(crate) fn show_selected_actions(&self) {
        if self.view != View::Apps {
            return;
        }
        let Some(actions) = self
            .search
            .state
            .selected_item()
            .map(|item| item.extra_actions.clone())
            .filter(|actions| !actions.is_empty())
        else {
            return;
        };
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        show_actions_popover(&layout.search_entry.clone().upcast(), actions);
    }

    /// Show the search prefix hotkeys (C9) in a popover anchored to the
    /// footer's mode label; opened by clicking that label.
    pub(crate) fn show_hotkeys(&self) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        show_hotkeys_popover(&layout.mode_label.clone().upcast());
    }

    /// Activate a secondary action from a result row's right-click menu
    /// (e.g. an app's "New Window"); closes the launcher like Enter.
    pub(crate) fn activate_action(&mut self, action: &Action) {
        match gdk::Display::default() {
            Some(display) => crate::actions::execute(action, &display.clipboard()),
            None => warn!("no display — cannot execute action"),
        }
        self.reset_after_activation();
    }
}
