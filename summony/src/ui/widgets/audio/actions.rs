//! User-intent handling: turns `Action`s from the panel into PipeWire
//! mutations and snapshot updates on the background task.

use super::core;
use super::{Action, AudioInner, pins, poll};
use crate::ui::widgets::post_refresh;

/// User intents from the panel.
pub(super) async fn handle_action(inner: &AudioInner, action: Action) {
    match action {
        Action::Select { id } => {
            let name = name_of(inner, id);
            set_busy(inner, "Setting default device…".to_string());
            post_refresh("audio");
            let result = core::set_default(id).await;
            finish(inner, name, result, "Default device set");
            poll(inner).await;
        }
        Action::Mute { id } => {
            let name = name_of(inner, id);
            set_busy(inner, format!("Updating {name}…"));
            post_refresh("audio");
            let result = core::toggle_mute(id).await;
            finish(inner, name, result, "Mute updated");
            poll(inner).await;
        }
        Action::Pin { output, name } => {
            let Some(pinned) = pins::toggle(output, &name) else {
                return;
            };
            if let Ok(mut snap) = inner.snapshot.write() {
                snap.status = format!("{} {name}", if pinned { "Pinned" } else { "Unpinned" });
            }
        }
    }
}

/// The source's name from the last snapshot (empty when unknown).
fn name_of(inner: &AudioInner, id: u32) -> String {
    inner
        .snapshot
        .read()
        .ok()
        .and_then(|snap| {
            snap.sources
                .iter()
                .chain(snap.sinks.iter())
                .find(|s| s.id == id)
                .map(|s| s.name.clone())
        })
        .unwrap_or_default()
}

fn set_busy(inner: &AudioInner, status: String) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = true;
    snap.status = status;
}

fn finish(inner: &AudioInner, name: String, result: Result<(), String>, ok: &str) {
    let Ok(mut snap) = inner.snapshot.write() else {
        return;
    };
    snap.busy = false;
    snap.status = match result {
        Ok(()) => {
            if name.is_empty() {
                ok.to_string()
            } else {
                format!("{ok}: {name}")
            }
        }
        Err(e) => format!("Update failed: {e}"),
    };
}
