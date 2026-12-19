//! User-intent handling (D10): turns `Action`s from the panel into MPRIS
//! transport calls and snapshot updates on the background task.

use super::mpris::{next_track, play_pause, prev_track};
use super::state::{Action, MediaInner, set_unavailable};

/// User intents from the panel (D10).
pub(super) async fn handle_action(inner: &MediaInner, action: Action) {
    if let Action::Select { bus_name } = action {
        let Ok(mut snap) = inner.snapshot.write() else {
            return;
        };
        snap.selected = Some(bus_name);
        snap.status.clear();
        return;
    }
    let conn = match zbus::Connection::session().await {
        Ok(conn) => conn,
        Err(e) => {
            set_unavailable(inner, format!("D-Bus unavailable: {e}"));
            return;
        }
    };
    let Some(bus_name) = selected_name(inner) else {
        return;
    };
    let (what, result) = match action {
        Action::PlayPause => ("Play/pause", play_pause(&conn, &bus_name).await),
        Action::Next => ("Next", next_track(&conn, &bus_name).await),
        Action::Previous => ("Previous", prev_track(&conn, &bus_name).await),
        Action::Select { .. } => return,
    };
    finish_action(inner, what, result);
}

fn finish_action(inner: &MediaInner, what: &str, result: Result<(), String>) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.status = match result {
        Ok(()) => String::new(),
        Err(e) => format!("{what} failed: {e}"),
    };
}

fn selected_name(inner: &MediaInner) -> Option<String> {
    let Ok(snap) = inner.snapshot.read() else {
        return None;
    };
    snap.selected.clone()
}
