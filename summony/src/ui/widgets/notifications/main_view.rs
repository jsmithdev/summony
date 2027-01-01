//! Notification-center view (D14): rich rows with icons, app names,
//! timestamps, urgency accents, expandable bodies, a search/filter,
//! read/unread, and keyboard navigation.
//!
//! The view owns a [`RenderState`] (main thread only): the last rendered
//! entries and filter for change detection, plus the view-local
//! read/unread, selection, and expansion state. Rows are rebuilt only
//! when the snapshot or the filter actually changes; everything else is
//! a targeted class/label update. Read/unread stays view-local; the
//! history itself is the daemon-side store (D15).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gtk4::gdk;
use gtk4::prelude::*;

use super::WidgetHost;
use super::state::{Entry, EntryKey};
use super::{Action, NotifInner, NotifWidget, Widget};

/// Widgets the refresh closure and the filter handler update.
pub(super) struct MainView {
    pub(super) status: gtk4::Label,
    pub(super) filter: gtk4::Entry,
    pub(super) list: gtk4::ListBox,
}

/// One rendered row's widgets plus its entry identity (D14).
pub(super) struct RowWidgets {
    pub(super) key: EntryKey,
    pub(super) row: gtk4::Box,
    pub(super) button: gtk4::Button,
    pub(super) summary: gtk4::Label,
    pub(super) body: gtk4::Label,
}

/// View state (main thread only): change detection plus read/unread,
/// selection, and expansion (D14).
#[derive(Default)]
pub(super) struct RenderState {
    pub(super) last_entries: Vec<Entry>,
    pub(super) last_filter: String,
    pub(super) status_base: String,
    pub(super) seen: HashSet<EntryKey>,
    pub(super) selected: Option<EntryKey>,
    pub(super) expanded: Option<EntryKey>,
    pub(super) rows: Vec<RowWidgets>,
}

/// Build the notification-center view and register its refresh closure.
pub(super) fn build(widget: &NotifWidget, host: &mut WidgetHost) -> gtk4::Widget {
    let (content, view) = layout();
    let state = Rc::new(RefCell::new(RenderState::default()));
    attach_keys(&content, &state, widget.inner.clone());
    wire_filter(&view, &state, widget.inner.clone());
    super::main_refresh::register(host, widget.id(), widget.inner.clone(), &view, &state);
    content.upcast()
}

/// Build the view layout: title, status line, filter entry, and the
/// notification list.
fn layout() -> (gtk4::Box, MainView) {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    content.add_css_class("widget-content");
    content.add_css_class("notif-main");

    let title = gtk4::Label::builder().label("Notifications").build();
    title.add_css_class("notif-main-title");
    title.set_xalign(0.0);
    content.append(&title);

    let status = gtk4::Label::builder().label("").build();
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);

    let filter = gtk4::Entry::builder()
        .placeholder_text("Filter notifications…")
        .build();
    content.append(&filter);

    let list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .build();
    list.add_css_class("notif-list");
    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    (
        content,
        MainView {
            status,
            filter,
            list,
        },
    )
}

/// Attach the view's keyboard navigation. Capture phase is required so
/// the view sees Up/Down/Return/Escape before the window's bubble-phase
/// handlers (which hide the launcher on Escape) and before a focused row
/// button's own key activation (which would double-toggle the body).
fn attach_keys(content: &gtk4::Box, state: &Rc<RefCell<RenderState>>, inner: Arc<NotifInner>) {
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let state = state.clone();
    keys.connect_key_pressed(move |_ctrl, keyval, _code, _mods| {
        // Delete dismisses the selected row (D15): best-effort remote
        // dismiss + local hide. The row menu (D16) offers the same plus
        // open link / copy text / mute app.
        if keyval == gdk::Key::Delete {
            let entry = {
                let st = state.borrow();
                st.selected
                    .as_ref()
                    .and_then(|k| st.last_entries.iter().find(|e| &e.key() == k).cloned())
            };
            if let Some(entry) = entry {
                let _ = inner.actions.send(Action::DismissEntry(entry));
                return glib::Propagation::Stop;
            }
        }
        let (stop, focus) = {
            let mut st = state.borrow_mut();
            match keyval {
                gdk::Key::Up | gdk::Key::Down => {
                    let delta = if keyval == gdk::Key::Up { -1 } else { 1 };
                    (true, move_selected(&mut st, delta))
                }
                gdk::Key::Return | gdk::Key::KP_Enter => match st.selected.clone() {
                    Some(key) => {
                        select_and_see(&mut st, &key);
                        st.expanded = if st.expanded.as_ref() == Some(&key) {
                            None
                        } else {
                            Some(key)
                        };
                        apply_expansion(&mut st);
                        (true, None)
                    }
                    None => (true, st.rows.first().map(|r| r.button.clone())),
                },
                // Escape collapses an expanded body; with nothing
                // expanded it falls through to the window, which hides
                // the launcher (launcher-style Escape).
                gdk::Key::Escape => {
                    if st.expanded.take().is_some() {
                        apply_expansion(&mut st);
                        (true, None)
                    } else {
                        (false, None)
                    }
                }
                _ => (false, None),
            }
        };
        if let Some(f) = focus {
            f.grab_focus();
        }
        if stop {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    content.add_controller(keys);
}

/// Re-render the list whenever the filter text changes.
fn wire_filter(view: &MainView, state: &Rc<RefCell<RenderState>>, inner: Arc<NotifInner>) {
    let status_weak = view.status.downgrade();
    let list_weak = view.list.downgrade();
    // The closure must be 'static: own the Rc, don't borrow the parameter.
    let state = state.clone();
    view.filter.connect_changed(move |entry| {
        let (Some(status), Some(list)) = (status_weak.upgrade(), list_weak.upgrade()) else {
            return;
        };
        super::main_refresh::apply(&status, entry.text().as_str(), &list, &state, &inner);
    });
}

/// Move the selection by `delta` rows, clamped; with no selection, Down
/// picks the first row and Up the last. Re-tints the rows and returns
/// the newly selected row's button for focusing.
pub(super) fn move_selected(st: &mut RenderState, delta: i32) -> Option<gtk4::Button> {
    if st.rows.is_empty() {
        return None;
    }
    let pos = st
        .selected
        .as_ref()
        .and_then(|k| st.rows.iter().position(|r| &r.key == k));
    let next = match pos {
        Some(p) => {
            let p = p as i32 + delta;
            p.clamp(0, st.rows.len() as i32 - 1) as usize
        }
        None if delta > 0 => 0,
        None => st.rows.len() - 1,
    };
    st.selected = Some(st.rows[next].key.clone());
    retint(st);
    Some(st.rows[next].button.clone())
}

/// Select `key` and mark it seen (first time only): updates the row
/// tints and drops the unread emphasis from the summary.
pub(super) fn select_and_see(st: &mut RenderState, key: &EntryKey) {
    if st.selected.as_ref() != Some(key) {
        st.selected = Some(key.clone());
        retint(st);
    }
    if st.seen.insert(key.clone())
        && let Some(row) = st.rows.iter().find(|r| &r.key == key)
    {
        row.summary.remove_css_class("notif-unread");
    }
}

/// Re-tint all rows from `st.selected`.
fn retint(st: &mut RenderState) {
    for row in &st.rows {
        if st.selected.as_ref() == Some(&row.key) {
            row.row.add_css_class("notif-selected");
        } else {
            row.row.remove_css_class("notif-selected");
        }
    }
}

/// Re-apply the expanded state to every row's body label.
pub(super) fn apply_expansion(st: &mut RenderState) {
    for row in &st.rows {
        let expanded = st.expanded.as_ref() == Some(&row.key);
        set_body_expanded(&row.body, expanded);
    }
}

/// Collapse or expand a body label (D14). Collapsing also turns wrapping
/// off: GTK keeps `wrap` sticky, so a label wrapped once would stay
/// wrapped when collapsed back to a single line.
pub(super) fn set_body_expanded(body: &gtk4::Label, expanded: bool) {
    if expanded {
        body.set_lines(-1);
        body.set_wrap(true);
        body.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    } else {
        body.set_lines(1);
        body.set_wrap(false);
        body.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    }
}
