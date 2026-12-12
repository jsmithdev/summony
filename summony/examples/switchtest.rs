//! Throwaway: render switches in a layer-shell window (same focus
//! conditions as the daemon) over a known red background, to compare
//! track colors and surface geometry.
use gtk4::prelude::*;
use gtk4_layer_shell::LayerShell;

fn main() {
    let app = gtk4::Application::builder()
        .application_id("org.summony.SwitchTest")
        .build();
    app.connect_activate(|app| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(".swtest { background: #ff0000; }");
        gtk4::style_context_add_provider_for_display(
            &gtk4::gdk::Display::default().unwrap(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let win = gtk4::Window::builder().application(app).build();
        win.set_resizable(false);
        win.set_default_size(240, 120);
        let vbox = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .build();
        vbox.add_css_class("swtest");
        vbox.set_margin_start(16);
        vbox.set_margin_end(16);
        vbox.set_margin_top(16);
        vbox.set_margin_bottom(16);
        let on = gtk4::Switch::new();
        on.set_active(true);
        let off = gtk4::Switch::new();
        vbox.append(&on);
        vbox.append(&off);
        win.set_child(Some(&vbox));
        win.init_layer_shell();
        win.set_layer(gtk4_layer_shell::Layer::Overlay);
        win.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::None);
        win.set_anchor(gtk4_layer_shell::Edge::Top, true);
        win.set_anchor(gtk4_layer_shell::Edge::Left, true);
        win.present();
        glib::timeout_add_local(std::time::Duration::from_millis(15000), || {
            std::process::exit(0);
        });
    });
    app.run();
}
