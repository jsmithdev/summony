use std::collections::HashSet;
use std::sync::{OnceLock, RwLock};

type Pins = HashSet<(bool, String)>;

fn shared() -> &'static RwLock<Pins> {
    static PINS: OnceLock<RwLock<Pins>> = OnceLock::new();
    PINS.get_or_init(|| RwLock::new(Pins::new()))
}

pub(super) fn snapshot() -> Pins {
    shared().read().map(|pins| pins.clone()).unwrap_or_default()
}

pub(super) fn toggle(output: bool, name: &str) -> Option<bool> {
    let mut pins = shared().write().ok()?;
    let key = (output, name.to_string());
    if pins.remove(&key) {
        Some(false)
    } else {
        pins.insert(key);
        Some(true)
    }
}
