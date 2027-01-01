//! Main-view refresh (D14): pushes the latest snapshot into the
//! notification-center view (main thread only).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::gdk;
use gtk4::prelude::*;
use modron::Action;
use tokio::sync::mpsc;

use super::NotifInner;
use super::WidgetHost;
use super::main_view::{
    MainView, RenderState, RowWidgets, apply_expansion, select_and_see, set_body_expanded,
};
use super::menu;
use super::state::{
    Entry, Urgency, entry_urls, format_us, group_by_day, matches_filter, relative_us, status_text,
};

/// Register the refresh closure: pushes the latest snapshot into the
/// status line and the list (main thread only).
pub(super) fn register(
    host: &mut WidgetHost,
    id: &'static str,
    inner: Arc<NotifInner>,
    view: &MainView,
    state: &Rc<RefCell<RenderState>>,
) {
    let status_weak = view.status.downgrade();
    let filter_weak = view.filter.downgrade();
    let list_weak = view.list.downgrade();
    let state = state.clone();
    host.register(
        id,
        Box::new(move || {
            let (Some(status), Some(filter), Some(list)) = (
                status_weak.upgrade(),
                filter_weak.upgrade(),
                list_weak.upgrade(),
            ) else {
                return;
            };
            let filter_text = filter.text();
            apply(&status, filter_text.as_str(), &list, &state, &inner);
        }),
    );
}

/// Push the latest snapshot into the view (D14): updates the status
/// line, rebuilds the rows only when the snapshot or the filter
/// changed, and restores focus onto the selected row after a rebuild.
pub(super) fn apply(
    status: &gtk4::Label,
    filter: &str,
    list: &gtk4::ListBox,
    state: &Rc<RefCell<RenderState>>,
    inner: &NotifInner,
) {
    let Ok(snap) = inner.snapshot.read() else {
        return;
    };
    let base = status_text(&snap);
    // D15: the view renders the history store, not the live daemon read:
    // history survives restarts and per-item dismissals hide entries.
    let entries: &[Entry] = &snap.history;
    let focus = {
        let mut st = state.borrow_mut();
        let changed = entries != st.last_entries.as_slice() || filter != st.last_filter.as_str();
        if !changed && base == st.status_base {
            return;
        }
        st.last_entries = entries.to_vec();
        st.last_filter = filter.to_string();
        st.status_base = base.clone();
        if changed {
            render_rows(list, state, &mut st, entries, filter, &inner.actions)
        } else {
            None
        }
    };
    let unread = {
        let st = state.borrow();
        entries
            .iter()
            .filter(|e| !st.seen.contains(&e.key()))
            .count()
    };
    // The unread suffix only makes sense next to a status that has
    // entries to be unread in; "No notification daemon running · 0
    // unread" would be noise.
    let text = if !entries.is_empty() || unread > 0 {
        format!("{base} · {unread} unread")
    } else {
        base
    };
    status.set_text(&text);
    if let Some(f) = focus {
        f.grab_focus();
    }
}

/// Rebuild the list rows from `entries` (filtered by `filter`),
/// re-applying the view's selection/seen/expanded state. Returns the
/// button to re-focus after the rebuild — only when a row had focus
/// before and its selection survived (a rebuild must never steal focus
/// from the filter entry).
fn render_rows(
    list: &gtk4::ListBox,
    state: &Rc<RefCell<RenderState>>,
    st: &mut RenderState,
    entries: &[Entry],
    filter: &str,
    actions: &mpsc::UnboundedSender<super::Action>,
) -> Option<gtk4::Button> {
    let had_row_focus = st.rows.iter().any(|r| r.button.has_focus());
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    st.rows.clear();
    let filtered: Vec<Entry> = entries
        .iter()
        .filter(|e| matches_filter(e, filter))
        .cloned()
        .collect();
    if filtered.is_empty() {
        let empty = gtk4::Label::new(Some(if filter.is_empty() {
            "No notifications"
        } else {
            "No matching notifications"
        }));
        empty.add_css_class("dim-label");
        empty.add_css_class("notif-empty");
        list.append(&empty);
        return None;
    }
    let now_us = now_us();
    let display = gdk::Display::default();
    for group in group_by_day(&filtered, now_us) {
        if let Some(label) = &group.label {
            let header = gtk4::Label::new(Some(label));
            header.add_css_class("dim-label");
            header.add_css_class("notif-day");
            header.set_xalign(0.0);
            list.append(&header);
        }
        for &idx in &group.items {
            let entry = &filtered[idx];
            let key = entry.key();
            let seen = st.seen.contains(&key);
            let expanded = st.expanded.as_ref() == Some(&key);
            let row = build_row(entry, seen, expanded, now_us, display.as_ref(), actions);
            wire_row(&row, state, entry, actions);
            if st.selected.as_ref() == Some(&key) {
                row.row.add_css_class("notif-selected");
            }
            list.append(&row.row);
            st.rows.push(row);
        }
    }
    if had_row_focus {
        return st
            .rows
            .iter()
            .find(|r| st.selected.as_ref() == Some(&r.key))
            .map(|r| r.button.clone());
    }
    None
}

/// Wire one row's focus, click, and menu handlers (D14, D16).
fn wire_row(
    row: &RowWidgets,
    state: &Rc<RefCell<RenderState>>,
    entry: &Entry,
    actions: &mpsc::UnboundedSender<super::Action>,
) {
    let key = row.key.clone();
    let state_focus = state.clone();
    let focus = gtk4::EventControllerFocus::new();
    focus.connect_enter(move |_ctrl| {
        // Skip while a rebuild holds the state: GTK may fire focus
        // events while children are removed, and the rebuild
        // re-applies selection/seen/expansion afterwards.
        let Ok(mut st) = state_focus.try_borrow_mut() else {
            return;
        };
        select_and_see(&mut st, &key);
    });
    row.button.add_controller(focus);

    let key = row.key.clone();
    let state_click = state.clone();
    // D16: a row whose entry carries exactly one URL is a link row —
    // clicking it opens the link. Multi-URL and no-URL rows expand the
    // body as in D14. Enter (keyboard) toggles expansion either way.
    if let [url] = entry_urls(entry).as_slice() {
        let url = url.clone();
        row.button.connect_clicked(move |_btn| {
            let mut st = state_click.borrow_mut();
            select_and_see(&mut st, &key);
            if let Some(display) = gdk::Display::default() {
                crate::actions::execute(&Action::OpenUrl(url.clone()), &display.clipboard());
            }
        });
    } else {
        row.button.connect_clicked(move |_btn| {
            let mut st = state_click.borrow_mut();
            select_and_see(&mut st, &key);
            st.expanded = if st.expanded.as_ref() == Some(&key) {
                None
            } else {
                Some(key.clone())
            };
            apply_expansion(&mut st);
        });
    }

    // D16: right-click opens the row menu (the kebab button is the
    // other trigger). Capture phase, like the results rows: the event
    // must reach the row before the expand button consumes it.
    // Clone first: upcast consumes the handle, and the row itself is
    // needed below for the gesture. (glib clones share the object.)
    let row_widget = row.row.clone().upcast::<gtk4::Widget>();
    let entry_menu = entry.clone();
    let actions_menu = actions.clone();
    let click = gtk4::GestureClick::new();
    click.set_button(3);
    click.set_propagation_phase(gtk4::PropagationPhase::Capture);
    click.connect_released(move |_gesture, _n_press, _x, _y| {
        menu::show_row_menu(&row_widget, &entry_menu, &actions_menu);
    });
    row.row.add_controller(click);
}

/// Build one row's widgets (D14): an urgency-accented row box around a
/// flat button carrying the icon + app + time header, the summary, and
/// the collapsible body.
fn build_row(
    entry: &Entry,
    seen: bool,
    expanded: bool,
    now_us: i64,
    display: Option<&gdk::Display>,
    actions: &mpsc::UnboundedSender<super::Action>,
) -> RowWidgets {
    let key = entry.key();
    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .build();
    row.add_css_class("notif-row");
    match entry.urgency {
        Urgency::Critical => row.add_css_class("notif-critical"),
        Urgency::Low => row.add_css_class("notif-low"),
        Urgency::Normal => {}
    }

    let button = gtk4::Button::builder().build();
    button.add_css_class("flat");
    button.set_hexpand(true);
    let col = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(2)
        .build();
    col.set_hexpand(true);

    let header = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .build();
    let icon = gtk4::Image::new();
    icon.set_pixel_size(16);
    set_entry_icon(&icon, &entry.icon, display);
    header.append(&icon);
    let app = gtk4::Label::new(Some(&entry.app));
    app.add_css_class("dim-label");
    app.set_hexpand(true);
    app.set_xalign(0.0);
    app.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    header.append(&app);
    let time = gtk4::Label::new(Some(&format_us(entry.time_us)));
    time.add_css_class("dim-label");
    if let Some(t) = entry.time_us {
        time.set_tooltip_text(Some(&relative_us(now_us, t)));
    }
    header.append(&time);
    col.append(&header);

    let summary = gtk4::Label::new(Some(&entry.summary));
    summary.add_css_class("notif-summary");
    summary.set_xalign(0.0);
    summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    if !seen {
        summary.add_css_class("notif-unread");
    }
    col.append(&summary);

    let body = gtk4::Label::new(Some(&entry.body));
    body.set_xalign(0.0);
    body.set_visible(!entry.body.is_empty());
    set_body_expanded(&body, expanded);
    col.append(&body);

    button.set_child(Some(&col));
    row.append(&button);

    // D16: the row menu's kebab trigger — a sibling of the expand
    // button (nested buttons would fight over the click), top-aligned
    // so it sits by the header line.
    let kebab = gtk4::Button::from_icon_name("open-menu-symbolic");
    kebab.add_css_class("flat");
    kebab.set_valign(gtk4::Align::Start);
    kebab.set_tooltip_text(Some("Notification actions"));
    // Clone before upcast: the click connection below needs the button.
    let kebab_widget = kebab.clone().upcast::<gtk4::Widget>();
    let entry_kebab = entry.clone();
    let actions_kebab = actions.clone();
    kebab.connect_clicked(move |_btn| {
        menu::show_row_menu(&kebab_widget, &entry_kebab, &actions_kebab);
    });
    row.append(&kebab);

    RowWidgets {
        key,
        row,
        button,
        summary,
        body,
    }
}

/// Set a row icon (D14): empty falls back to the generic notification
/// symbol; a path (optionally `file://`) loads from disk when it
/// exists; otherwise a theme icon name when the theme has it.
fn set_entry_icon(icon: &gtk4::Image, name: &str, display: Option<&gdk::Display>) {
    const FALLBACK: &str = "preferences-system-notifications-symbolic";
    if name.is_empty() {
        icon.set_icon_name(Some(FALLBACK));
        return;
    }
    let path = name.strip_prefix("file://").unwrap_or(name);
    if path.starts_with('/') && std::path::Path::new(path).exists() {
        icon.set_from_file(Some(path));
        return;
    }
    if let Some(display) = display {
        let theme = gtk4::IconTheme::for_display(display);
        if theme.has_icon(path) {
            icon.set_icon_name(Some(path));
            return;
        }
    }
    icon.set_icon_name(Some(FALLBACK));
}

/// Current time in µs since the epoch (D14).
fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or_default()
}
