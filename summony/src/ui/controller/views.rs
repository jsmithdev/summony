use gtk4::prelude::*;

use crate::ui::layout::first_focusable;

use super::UiController;
use super::view::View;

impl UiController {
    /// Ctrl+arrow cycles through all views, wrapping at either end.
    pub(crate) fn nav_view(&mut self, delta: i32) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() {
            return;
        }
        let target = self.view.step(delta);
        if target == self.view {
            return;
        }
        self.view = target;
        self.start_view_transition(
            match target {
                View::Apps => "apps",
                View::Bluetooth => "bluetooth",
                View::Wifi => "wifi",
                View::Media => "media",
                View::Audio => "audio",
                View::Notif => "notif",
            },
            delta,
        );
    }

    /// Switch the stack's visible child; GtkStack runs the slide on the
    /// frame clock (a transform — no per-frame re-layout). The target
    /// child is already visible during the transition, so focus moves
    /// with it now.
    fn start_view_transition(&mut self, name: &'static str, delta: i32) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        layout.view_stack.set_transition_type(if delta > 0 {
            gtk4::StackTransitionType::SlideLeft
        } else {
            gtk4::StackTransitionType::SlideRight
        });
        layout.view_stack.set_visible_child_name(name);
        let target = match name {
            "apps" => Some(layout.search_entry.clone().upcast()),
            "bluetooth" => first_focusable(&layout.bt_col.clone().upcast()),
            "wifi" => first_focusable(&layout.wifi_col.clone().upcast()),
            "media" => first_focusable(&layout.media_col.clone().upcast()),
            "audio" => first_focusable(&layout.audio_col.clone().upcast()),
            "notif" => first_focusable(&layout.notif_col.clone().upcast()),
            _ => None,
        };
        if let Some(f) = target {
            f.grab_focus();
        }
    }

    /// Open the notification-center view (bell click, D14).
    pub(crate) fn open_notifications(&mut self) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !layout.window.is_visible() || self.view == View::Notif {
            return;
        }
        self.view = View::Notif;
        // NLL: the `layout` borrow ends before this &mut self call.
        self.start_view_transition("notif", 1);
    }
}
