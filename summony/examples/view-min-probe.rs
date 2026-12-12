//! Probe v3: what does the SlideLeft transition actually render?
//!
//! The v2 probe used a uniform magenta child, which is indistinguishable
//! under any slice of the over-allocated child. v3 uses a child with
//! fixed-width edge markers so the visible slice is identifiable:
//!
//!   [magenta 100px][cyan hexpand][yellow 100px]
//!
//! Window 733x480, one SlideLeft revealer (1000ms), revealed at t=4s,
//! dumps every 100ms from 3.5s, self-exit at 10s. Layer-shell mode via
//! PROBE_LAYER=1 (NOT a CLI arg).

use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::sync::OnceLock;
use std::time::Instant;

static T0: OnceLock<Instant> = OnceLock::new();

fn now_ms() -> u128 {
    T0.get().unwrap().elapsed().as_millis()
}

fn main() {
    let app = gtk4::Application::default();
    app.connect_activate(|app| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(
            ".m { background: magenta; } .c { background: cyan; } .y { background: yellow; }",
        );
        gtk4::style_context_add_provider_for_display(
            &gtk4::gdk::Display::default().unwrap(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let win = gtk4::Window::builder().application(app).build();
        win.set_resizable(false);
        win.set_default_size(733, 480);
        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .build();
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .build();
        content.set_vexpand(true);
        let m = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        m.add_css_class("m");
        m.set_size_request(100, -1);
        content.append(&m);
        let c = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        c.add_css_class("c");
        c.set_hexpand(true);
        content.append(&c);
        let y = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        y.add_css_class("y");
        y.set_size_request(100, -1);
        content.append(&y);
        let rev = gtk4::Revealer::builder().child(&content).build();
        rev.set_hexpand(true);
        rev.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
        rev.set_transition_duration(1000);
        rev.set_reveal_child(false);
        rev.set_visible(true);
        root.append(&rev);
        win.set_child(Some(&root));
        if std::env::var("PROBE_LAYER").is_ok() {
            win.init_layer_shell();
            win.set_layer(Layer::Overlay);
            win.set_keyboard_mode(KeyboardMode::OnDemand);
        }
        win.connect_map(move |_| println!("[map] t={}ms", now_ms()));
        win.connect_unmap(move |_| println!("[unmap] t={}ms", now_ms()));
        win.present();
        println!("[present] t={}ms", now_ms());

        let r = rev.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(4000), move || {
            r.set_reveal_child(true);
            println!("[reveal] t={}ms", now_ms());
            glib::ControlFlow::Break
        });
        let (w, r, b) = (win.clone(), rev.clone(), content.clone());
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            if now_ms() >= 3500 {
                let a = r.allocation();
                let ca = b.allocation();
                println!(
                    "[dump] t={}ms win={}x{} rev=({},{},{},{}) revealed={} child=({},{},{},{})",
                    now_ms(),
                    w.allocation().width(),
                    w.allocation().height(),
                    a.x(),
                    a.y(),
                    a.width(),
                    a.height(),
                    r.is_child_revealed(),
                    ca.x(),
                    ca.y(),
                    ca.width(),
                    ca.height(),
                );
            }
            glib::ControlFlow::Continue
        });
        glib::timeout_add_local(std::time::Duration::from_millis(10000), || {
            std::process::exit(0);
        });
    });
    T0.set(Instant::now()).unwrap();
    app.run();
}
