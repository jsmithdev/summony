//! Launcher UI facade and thread-local GTK state.

mod controller;
mod iris;
mod layout;
mod results;
mod state;
pub mod theme;
mod widgets;

pub use controller::UiController;
pub use iris::install_css;
pub use state::{GtkState, install, quit, with_state};

/// Defer a controller call to avoid re-entrant mutable GTK-state borrows.
fn later(f: impl FnOnce(&mut GtkState) + 'static) {
    glib::idle_add_local_once(move || {
        let _ = with_state(f);
    });
}
