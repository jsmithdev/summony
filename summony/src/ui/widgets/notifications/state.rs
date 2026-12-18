//! Data model (D11b): the notification entry, the observed daemon
//! (backend), and the pure helpers for decoding daemon history and
//! formatting it for the panel.

use std::collections::HashMap;

use zbus::wire::OwnedVariant;

use super::Snapshot;

/// One notification entry for the panel (D11b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) summary: String,
    pub(super) app: String,
    /// µs since the epoch (dunst only; mako has no timestamps).
    pub(super) time_us: Option<i64>,
}

/// Which daemon we are observing (D11a).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Backend {
    /// No `org.freedesktop.Notifications` owner on the session bus.
    #[default]
    None,
    /// Some daemon owns the name, but it is not supported in v1.
    Unsupported {
        daemon: String,
    },
    Dunst {
        displayed: u32,
        entries: Vec<Entry>,
    },
    Mako {
        displayed: u32,
        entries: Vec<Entry>,
    },
}

impl Backend {
    pub(super) fn supported(&self) -> bool {
        matches!(self, Self::Dunst { .. } | Self::Mako { .. })
    }

    pub(super) fn is_dunst(&self) -> bool {
        matches!(self, Self::Dunst { .. })
    }

    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unsupported { .. } => "unsupported",
            Self::Dunst { .. } => "dunst",
            Self::Mako { .. } => "mako",
        }
    }

    pub(super) fn displayed(&self) -> u32 {
        match self {
            Self::Dunst { displayed, .. } | Self::Mako { displayed, .. } => *displayed,
            _ => 0,
        }
    }

    pub(super) fn entries(&self) -> &[Entry] {
        match self {
            Self::Dunst { entries, .. } | Self::Mako { entries, .. } => entries,
            _ => &[],
        }
    }
}

/// Read a string field from a daemon history entry (D11b).
pub(super) fn dict_str(d: &HashMap<String, OwnedVariant>, key: &str) -> String {
    d.get(key)
        .and_then(|v| v.downcast_ref::<String>().ok())
        .unwrap_or_default()
}

/// Read a µs-since-epoch timestamp field from a dunst history entry (D11b).
pub(super) fn dict_i64(d: &HashMap<String, OwnedVariant>, key: &str) -> Option<i64> {
    d.get(key).and_then(|v| v.downcast_ref::<i64>().ok())
}

/// Format a µs-since-epoch timestamp as `HH:MM` local (D11b).
pub(super) fn format_us(time_us: Option<i64>) -> String {
    let Some(us) = time_us else {
        return String::new();
    };
    // Only HH:MM is shown, so truncating to whole seconds is fine.
    let Ok(dt) = glib::DateTime::from_unix_local(us.div_euclid(1_000_000)) else {
        return String::new();
    };
    dt.format("%H:%M")
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// The panel's status line (D11b).
pub(super) fn status_text(snap: &Snapshot) -> String {
    if !snap.status.is_empty() {
        return snap.status.clone();
    }
    match &snap.backend {
        Backend::None => "No notification daemon running".to_string(),
        Backend::Unsupported { daemon } => {
            format!("Daemon '{daemon}' not supported (v1: dunst, mako)")
        }
        backend => format!(
            "{} · {} displayed · {} in history",
            backend.name(),
            backend.displayed(),
            backend.entries().len()
        ),
    }
}
