//! Muted apps (D16): apps whose notifications do not badge. The set is
//! process-wide and runtime-only — persistence is a config surface
//! (D19 per BACKLOG), so mutes reset on daemon restart.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, OnceLock};

static MUTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn store() -> &'static Mutex<HashSet<String>> {
    MUTED.get_or_init(Default::default)
}

/// Lock the set, recovering from a poisoned lock (the guard is only ever
/// dropped while holding it; a panic mid-toggle must not wedge the UI).
fn lock() -> MutexGuard<'static, HashSet<String>> {
    store().lock().unwrap_or_else(|p| p.into_inner())
}

/// Whether `app`'s notifications are muted (D16).
pub(super) fn is_muted(app: &str) -> bool {
    lock().contains(app)
}

/// Flip `app`'s mute state; returns whether it is muted afterwards.
pub(super) fn toggle(app: &str) -> bool {
    let mut set = lock();
    if set.remove(app) {
        false
    } else {
        set.insert(app.to_string());
        true
    }
}

/// A copy of the whole muted set (D16), for badge filtering.
pub(super) fn all() -> HashSet<String> {
    lock().clone()
}
