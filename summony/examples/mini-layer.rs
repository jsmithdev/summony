use gtk4::prelude::*;
use gtk4_layer_shell::LayerShell;
use std::sync::OnceLock;
use std::time::Instant;

static T0: OnceLock<Instant> = OnceLock::new();
fn now_ms() -> u128 {
    T0.get().unwrap().elapsed().as_millis()
}

fn make_revealer(visible: bool) -> gtk4::Revealer {
    let bt = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    bt.set_vexpand(true);
    bt.add_css_class("leak-test");
    bt.append(&gtk4::Label::new(Some("bt")));
    let rev = gtk4::Revealer::builder().child(&bt).build();
    rev.set_hexpand(true);
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
    rev.set_transition_duration(1000);
    rev.set_reveal_child(false);
    rev.set_visible(visible);
    rev
}

fn main() {
    let app = gtk4::Application::default();
    app.connect_activate(|app| {
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(".leak-test { background: red; }");
        gtk4::style_context_add_provider_for_display(
            &gtk4::gdk::Display::default().unwrap(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let win = gtk4::Window::builder().application(app).build();
        win.set_resizable(false);
        win.set_default_size(1000, 480);
        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .build();
        root.set_margin_start(16);
        root.set_margin_end(16);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        let rev_a = make_revealer(true);
        let rev_b = make_revealer(false);
        root.append(&rev_a);
        if std::env::args().any(|a| a == "two") {
            root.append(&rev_b);
        }
        win.set_child(Some(&root));
        win.init_layer_shell();
        win.set_layer(gtk4_layer_shell::Layer::Overlay);
        win.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::OnDemand);
        win.connect_map(move |_| println!("[map] t={}ms", now_ms()));
        win.connect_unmap(move |_| println!("[unmap] t={}ms", now_ms()));
        win.connect_close_request(move |_| {
            println!("[close-request] t={}ms", now_ms());
            glib::Propagation::Proceed
        });
        win.present();
        println!("[present] t={}ms", now_ms());
        let (a, b) = (rev_a.clone(), rev_b.clone());
        glib::timeout_add_local(std::time::Duration::from_millis(4000), move || {
            a.set_reveal_child(true);
            b.set_visible(true);
            b.set_reveal_child(true);
            println!("[reveal] t={}ms", now_ms());
            glib::ControlFlow::Break
        });
        glib::timeout_add_local(std::time::Duration::from_millis(9000), || {
            std::process::exit(0);
        });
    });
    T0.set(Instant::now()).unwrap();
    app.run();
}
