use gtk4::prelude::*;

use crate::config::Sidebar as SidebarSide;
use crate::ui::layout::{WINDOW_HEIGHT, first_focusable, hide_when_closed, window_width};

use super::UiController;
use super::view::View;

impl UiController {
    pub(crate) fn refocus_entry(&mut self) {
        if self.view != View::Apps {
            return;
        }
        if let Some(layout) = self.layout.as_ref()
            && layout.window.is_visible()
            && !layout.search_entry.has_focus()
        {
            layout.search_entry.grab_focus();
            layout.search_entry.set_position(-1);
        }
    }

    /// Arrow key on the search entry (cursor at the dock-side edge):
    /// open the sidebar and move focus into
    /// the first focusable panel.
    pub(crate) fn open_sidebar_and_focus_dock(&mut self) {
        if self.sidebar_side == SidebarSide::None || !self.has_widgets {
            return;
        }
        if !self.sidebar_open {
            self.sidebar_open = true;
            self.sync_sidebar();
        }
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let dock = match self.sidebar_side {
            SidebarSide::Left => &layout.left_dock,
            SidebarSide::Right => &layout.right_dock,
            SidebarSide::None => return,
        };
        if let Some(target) = first_focusable(&dock.clone().upcast()) {
            target.grab_focus();
        }
    }

    /// Arrow key inside the sidebar: close it and return focus to the
    /// search entry.
    pub(crate) fn close_sidebar_and_focus_menu(&mut self) {
        if !self.sidebar_open {
            return;
        }
        self.sidebar_open = false;
        self.sync_sidebar();
        if let Some(layout) = self.layout.as_ref() {
            layout.search_entry.grab_focus();
            layout.search_entry.set_position(-1);
        }
    }

    /// Sync the dock revealers + window width to the current sidebar state.
    pub(super) fn sync_sidebar(&mut self) {
        let Some(layout) = self.layout.as_mut() else {
            return;
        };
        let open = self.sidebar_open && self.sidebar_side != SidebarSide::None && self.has_widgets;
        self.sidebar_open = open;
        let left = open && self.sidebar_side == SidebarSide::Left;
        let right = open && self.sidebar_side == SidebarSide::Right;
        if left {
            layout.left_revealer.set_visible(true);
        }
        if right {
            layout.right_revealer.set_visible(true);
        }
        layout.left_revealer.set_reveal_child(left);
        layout.right_revealer.set_reveal_child(right);
        if !left {
            hide_when_closed(&layout.left_revealer);
        }
        if !right {
            hide_when_closed(&layout.right_revealer);
        }
        layout
            .window
            .set_default_size(window_width(open), WINDOW_HEIGHT);
    }
}
