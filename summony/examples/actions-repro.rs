//! Probe: right-click actions popover on GTK 4.24 (parentless `Popover`).
//!
//! Mirrors `ui::results::show_actions_popover` in a layer-shell overlay
//! window (search entry + result rows) and tests two hypotheses:
//!
//! A (lifetime): the real code presents the popover from a *local*
//!   variable. If GTK does not hold a reference to the presented
//!   popover, dropping the binding destroys it. We present, drop the
//!   strong ref, and check whether a weak ref survives.
//!
//! B (anchoring): `set_pointing_to` on a parentless popover — is the
//!   rectangle in the anchor window's coordinates (current code) or in
//!   screen coordinates? We present a kept-alive popover with each and
//!   take `grim` screenshots (/tmp/pop-probe-A.png, /tmp/pop-probe-B.png).

use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const TITLE: &str = "summony-pop-probe";

fn main() {
    let app = gtk4::Application::builder().build();
    app.connect_activate(move |app| {
        let win = gtk4::Window::builder()
            .application(app)
            .title(TITLE)
            .default_width(480)
            .default_height(360)
            .build();

        let entry = gtk4::Entry::builder().placeholder_text("Search").build();
        entry.set_text("brave");
        let (list, row0) = build_list(&["Brave", "Disks", "Search DuckDuckGo for bra"]);

        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .build();
        root.append(&entry);
        root.append(&list);
        win.set_child(Some(&root));

        win.init_layer_shell();
        win.set_layer(Layer::Overlay);
        win.set_keyboard_mode(KeyboardMode::OnDemand);
        NativeExt::realize(&win);
        win.present();
        entry.grab_focus();

        glib::timeout_add_local(Duration::from_millis(700), move || {
            let Some(row) = row0.borrow().clone() else {
                println!("[probe] no row found");
                std::process::exit(1);
            };
            let alloc = row.allocation();
            println!(
                "[probe] row alloc: x={} y={} w={} h={}",
                alloc.x(),
                alloc.y(),
                alloc.width(),
                alloc.height()
            );
            let origin = window_origin();
            println!("[probe] window origin: {origin:?}");

            // Dump the compositor's window list for debugging the origin
            // lookup.
            if let Ok(out) = std::process::Command::new("hyprctl")
                .args(["windows", "-j"])
                .output()
            {
                let _ = std::fs::write("/tmp/hyprctl.json", out.stdout);
            }

            // --- Variant A: the popover kept alive (the inner closure
            // holds a strong ref), presented with the row's window
            // allocation — the current code's anchoring.
            let pop = make_popover(Some(alloc));
            pop.present();
            let pop_a = pop.clone();
            glib::timeout_add_local(Duration::from_millis(800), move || {
                println!(
                    "[A] kept alive: visible={} mapped={}",
                    pop_a.is_visible(),
                    pop_a.is_mapped()
                );
                screenshot("/tmp/pop-probe-A.png");
                std::process::exit(0);
            });
            glib::ControlFlow::Break
        });
    });
    app.run();
}

/// A ListView of plain rows (Box + label), like the real result rows.
/// Returns the list and a cell that holds the first row's Box (the
/// popover anchor) once the row is realized.
fn build_list(titles: &[&str]) -> (gtk4::ListView, Rc<RefCell<Option<gtk4::Widget>>>) {
    let model = gtk4::gio::ListStore::builder()
        .item_type(gtk4::Label::static_type())
        .build();
    for t in titles {
        model.append(&gtk4::Label::builder().label(*t).build());
    }
    let selection = gtk4::SingleSelection::builder().model(&model).build();
    selection.set_autoselect(false);
    let list = gtk4::ListView::builder().model(&selection).build();

    let first_row: Rc<RefCell<Option<gtk4::Widget>>> = Rc::new(RefCell::new(None));
    let factory = gtk4::SignalListItemFactory::new();
    let first_row_setup = first_row.clone();
    factory.connect_setup(move |_factory, obj| {
        let Some(item) = obj.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        row.add_css_class("result-row");
        let label = gtk4::Label::builder().build();
        label.set_xalign(0.0);
        row.append(&label);
        item.set_child(Some(&row));
        if first_row_setup.borrow().is_none() {
            *first_row_setup.borrow_mut() = Some(row.clone().upcast());
        }
    });
    factory.connect_bind(move |_factory, obj| {
        let Some(item) = obj.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        let Some(t) = item.item().and_downcast::<gtk4::Label>() else {
            return;
        };
        if let Some(label) = item
            .child()
            .and_downcast::<gtk4::Box>()
            .and_then(|row| row.first_child().and_downcast::<gtk4::Label>())
        {
            label.set_text(&t.label());
        }
    });
    list.set_factory(Some(&factory));
    (list, first_row)
}

/// The same popover construction as `show_actions_popover`.
fn make_popover(pointing_to: Option<gtk4::gdk::Rectangle>) -> gtk4::Popover {
    let popover = gtk4::Popover::new();
    popover.set_pointing_to(pointing_to.as_ref());
    popover.set_position(gtk4::PositionType::Bottom);
    popover.add_css_class("item-menu-popover");
    let menu = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    menu.add_css_class("item-menu");
    for action in ["New Window", "New Incognito Window"] {
        let l = gtk4::Label::new(Some(action));
        l.set_xalign(0.0);
        let b = gtk4::Button::builder().child(&l).build();
        b.add_css_class("flat");
        b.set_hexpand(true);
        menu.append(&b);
    }
    popover.set_child(Some(&menu));
    popover
}

/// The window's screen origin, via `hyprctl windows -j`.
fn window_origin() -> Option<(i32, i32)> {
    let out = std::process::Command::new("hyprctl")
        .args(["windows", "-j"])
        .output()
        .ok()?;
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    for w in val.as_array()? {
        if w.get("title")?.as_str()? == TITLE {
            let at = w.get("at")?.as_array()?;
            return Some((at[0].as_i64()? as i32, at[1].as_i64()? as i32));
        }
    }
    None
}

fn screenshot(path: &str) {
    let out = std::process::Command::new("grim").arg(path).output();
    println!(
        "[probe] screenshot: {}",
        match out {
            Ok(o) if o.status.success() => format!("ok -> {path}"),
            Ok(o) => format!("failed: {:?}", o.status),
            Err(e) => format!("error: {e}"),
        }
    );
}
