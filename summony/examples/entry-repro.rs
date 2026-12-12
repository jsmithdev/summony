//! Repro for "key press selects the search entry's text" (user report).
//!
//! Mirrors the real UI flow: layer-shell overlay window (so the compositor
//! actually gives it keyboard focus), entry + ListView + SingleSelection
//! (autoselect off), `selection-changed` → deferred `entry.grab_focus()`
//! (the real `refocus_entry`), and the `sync_model` cycle
//! (`remove_all` + append + `set_selected`). Types via `set_text` and
//! reports the window/entry focus + selection after each step.

use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::time::Duration;

fn report(tag: &str, win: &gtk4::Window, entry: &gtk4::Entry) {
    let sel = match entry.selection_bounds() {
        Some((s, e)) if s != e => format!("SELECTED {s}..{e} ({:?})", entry.text()),
        Some((s, _)) => format!("cursor@{s}"),
        None => "no cursor".to_string(),
    };
    println!(
        "[{tag}] win_focus={} entry_focus={} {sel}",
        win.is_focus(),
        entry.is_focus()
    );
}

fn main() {
    let app = gtk4::Application::builder().build();

    app.connect_activate(move |app| {
        let win = gtk4::Window::builder()
            .application(app)
            .default_width(480)
            .default_height(360)
            .build();
        let entry = gtk4::Entry::builder().placeholder_text("Search").build();

        let model = gtk4::gio::ListStore::builder()
            .item_type(gtk4::Label::static_type())
            .build();
        let selection = gtk4::SingleSelection::builder().model(&model).build();
        selection.set_autoselect(false);
        let list = gtk4::ListView::builder().model(&selection).build();

        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .build();
        root.append(&entry);
        root.append(&list);
        win.set_child(Some(&root));

        // Layer-shell setup before realize, like the real app.
        win.init_layer_shell();
        win.set_layer(Layer::Overlay);
        win.set_keyboard_mode(KeyboardMode::OnDemand);
        NativeExt::realize(&win);

        // The real refocus_entry: selection change → deferred grab_focus.
        let entry_focus = entry.clone();
        selection.connect_selection_changed(move |_sel, _p, _n| {
            let entry_focus = entry_focus.clone();
            glib::idle_add_local_once(move || {
                entry_focus.grab_focus();
            });
        });

        win.present();
        entry.grab_focus();

        // Staged scenario; each step runs in its own timeout so the
        // deferred refocus idles get to run in between (like the real
        // app, where the refocus lands ~80 ms after the keystroke).
        let (w, e, m, s) = (win.clone(), entry.clone(), model.clone(), selection.clone());
        glib::timeout_add_local(Duration::from_millis(400), {
            let (w, e) = (w.clone(), e.clone());
            move || {
                report("map", &w, &e);

                // Keystroke 1: type "a".
                e.set_text("a");
                report("type 'a' (pre-refocus)", &w, &e);
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local(Duration::from_millis(700), {
            let (w, e, m) = (w.clone(), e.clone(), m.clone());
            move || {
                // Sync cycle with no list selection (pure typing).
                m.remove_all();
                for i in 0..5 {
                    m.append(&gtk4::Label::builder().label(format!("item {i}")).build());
                }
                report("sync, no select (pre-refocus)", &w, &e);
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local(Duration::from_millis(1000), {
            let (w, e, m, s) = (w.clone(), e.clone(), m.clone(), s.clone());
            move || {
                // Refocus from the previous sync has run by now.
                report("after refocus idle", &w, &e);

                // Keystroke 2: type "ab".
                e.set_text("ab");
                // Sync cycle WITH set_selected (as after a ↓ press).
                m.remove_all();
                for i in 0..5 {
                    m.append(&gtk4::Label::builder().label(format!("item {i}")).build());
                }
                s.set_selected(0);
                report("type 'ab' + set_selected(0)", &w, &e);
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local(Duration::from_millis(1300), {
            let (w, e) = (w.clone(), e.clone());
            move || {
                report("after 2nd refocus idle", &w, &e);

                // Explicit grab_focus on the (hopefully) focused entry.
                e.grab_focus();
                report("explicit grab_focus", &w, &e);

                let has_sel = matches!(e.selection_bounds(), Some((a, b)) if a != b);
                if has_sel {
                    println!("=> BUG REPRODUCED: entry text is selected; next key replaces it");
                } else {
                    println!("=> no selection at end");
                }
                std::process::exit(0);
            }
        });
    });

    app.run();
}
