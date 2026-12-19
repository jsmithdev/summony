use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::ui::iris::IrisWindow;
use crate::ui::later;

/// The fullscreen scrim behind the card (Material's "scrim"): a separate
/// layer window (`top`, below the card's `overlay`) that darkens the
/// desktop. It shares the card's iris reveal — the same circle, same
/// center, same radius — and is hidden/shown with the card.
///
/// KeyboardMode::None keeps it out of the focus chain; the card keeps
/// the keyboard.
pub(super) fn build() -> IrisWindow {
    let scrim = IrisWindow::new();
    scrim.add_css_class("summony-scrim");
    // A window with no child draws nothing (GtkWindow only snapshots its
    // child), so the scrim carries an empty box even though it is just a
    // background.
    let scrim_background = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    scrim_background.add_css_class("summony-scrim-background");
    scrim.set_child(Some(&scrim_background));
    scrim.init_layer_shell();
    scrim.set_layer(Layer::Top);
    scrim.set_anchor(Edge::Top, true);
    scrim.set_anchor(Edge::Bottom, true);
    scrim.set_anchor(Edge::Left, true);
    scrim.set_anchor(Edge::Right, true);
    scrim.set_keyboard_mode(KeyboardMode::None);
    NativeExt::realize(&scrim);
    // Clicking the scrim (i.e. outside the card) dismisses the launcher.
    let scrim_click = gtk4::GestureClick::new();
    scrim_click.connect_released(move |_gesture, _n_press, _x, _y| {
        later(|s| {
            let _ = s.ui.hide();
        });
    });
    scrim.add_controller(scrim_click);
    scrim
}
