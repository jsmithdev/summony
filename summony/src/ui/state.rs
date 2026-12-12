use gtk4::gio::prelude::ApplicationExt;

use super::UiController;
use super::theme::Theme;

/// GTK-owned daemon state, confined to the main loop thread.
pub struct GtkState {
    pub app: gtk4::Application,
    pub ui: UiController,
    /// CSS theme (D6): the user stylesheet's provider + reload entry point.
    pub theme: Theme,
}

std::thread_local! {
    static GTK_STATE: std::cell::RefCell<Option<GtkState>> = const { std::cell::RefCell::new(None) };
}

pub fn install(state: GtkState) {
    GTK_STATE.with(|s| *s.borrow_mut() = Some(state));
}

pub fn with_state<R>(f: impl FnOnce(&mut GtkState) -> R) -> Option<R> {
    GTK_STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

pub fn quit() {
    with_state(|s| s.app.quit());
}
