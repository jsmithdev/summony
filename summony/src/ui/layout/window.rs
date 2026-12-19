use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use tracing::warn;

use crate::ui::iris::IrisWindow;

use super::{WINDOW_HEIGHT, WINDOW_WIDTH};

/// The launcher card window: an IrisWindow that clips its rendering to a
/// growing circle on show (D6 theming does not exist yet, so the reveal
/// is a one-off feature).
pub(super) fn build(app: &gtk4::Application) -> (IrisWindow, gtk4::Box) {
    let window = IrisWindow::new();
    window.set_title(Some("summony"));
    window.set_default_size(WINDOW_WIDTH, WINDOW_HEIGHT);
    window.set_resizable(false);
    window.add_css_class("summony-window");
    window.set_application(Some(app));
    let root = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    root.add_css_class("summony-card");
    (window, root)
}

/// Attach the layer shell so the card overlays the desktop.
pub(super) fn init_layer_shell(window: &IrisWindow) {
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::OnDemand);
    NativeExt::realize(window);
    if !window.is_layer_window() {
        warn!(
            "layer shell unavailable — window will not overlay (is a layer-shell compositor running?)"
        );
    }
}
