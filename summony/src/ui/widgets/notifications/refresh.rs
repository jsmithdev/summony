//! Panel wiring + refresh (D11b): connects the action buttons and
//! registers the panel's refresh closure (main thread only).

use std::sync::Arc;

use gtk4::prelude::*;

use crate::ui::widgets::{TopBar, WidgetHost};

use super::panel::Panel;
use super::rows::rebuild_rows;
use super::state::{format_us, status_text};
use super::{Action, NotifInner};

/// Connect the action buttons and register the panel's refresh closure
/// with `host` (D11b).
pub(super) fn register_refresh(
    panel: &Panel,
    host: &mut WidgetHost,
    id: &'static str,
    inner: Arc<NotifInner>,
    top_bar: &TopBar,
) {
    let inner_dismiss = inner.clone();
    panel.dismiss_btn.connect_clicked(move |_btn| {
        let _ = inner_dismiss.actions.send(Action::DismissAll);
    });
    let inner_clear = inner.clone();
    panel.clear_btn.connect_clicked(move |_btn| {
        let _ = inner_clear.actions.send(Action::ClearHistory);
    });

    let list_weak = panel.list.downgrade();
    let status_weak = panel.status.downgrade();
    let dismiss_weak = panel.dismiss_btn.downgrade();
    let clear_weak = panel.clear_btn.downgrade();
    // The bell lives in the top bar (not this panel), so it is
    // captured directly; the closure is dropped on sidebar rebuild.
    let bell = top_bar.bell.clone();
    let bell_badge = top_bar.bell_badge.clone();
    // Last rendered rows, for change detection (main thread only).
    let last_rendered = std::cell::RefCell::new(Vec::<(String, String, String)>::new());

    host.register(
        id,
        Box::new(move || {
            let Ok(snap) = inner.snapshot.read() else {
                return;
            };
            let supported = snap.backend.supported();
            let displayed = snap.backend.displayed();
            let is_dunst = snap.backend.is_dunst();

            if let Some(status) = status_weak.upgrade() {
                status.set_text(&status_text(&snap));
            }
            if let Some(list) = list_weak.upgrade() {
                let rendered: Vec<(String, String, String)> = snap
                    .backend
                    .entries()
                    .iter()
                    .map(|e| {
                        (
                            e.summary.clone(),
                            e.app.clone(),
                            if is_dunst {
                                format_us(e.time_us)
                            } else {
                                String::new()
                            },
                        )
                    })
                    .collect();
                if rendered != *last_rendered.borrow() {
                    rebuild_rows(&list, &rendered);
                    *last_rendered.borrow_mut() = rendered;
                }
            }
            if let Some(dismiss) = dismiss_weak.upgrade() {
                dismiss.set_sensitive(supported);
            }
            if let Some(clear) = clear_weak.upgrade() {
                clear.set_visible(is_dunst);
            }
            // Bell + unread badge (D11b): the badge shows the number
            // of currently displayed notifications — an approximation
            // of "unread".
            bell.set_visible(supported);
            let badge_text = if displayed > 0 {
                displayed.to_string()
            } else {
                String::new()
            };
            bell_badge.set_text(&badge_text);
            bell_badge.set_visible(supported && displayed > 0);
        }),
    );
}
