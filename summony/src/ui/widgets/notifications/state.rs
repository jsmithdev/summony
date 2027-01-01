//! Data model (D11b, D14): the notification entry, the observed daemon
//! (backend), and the pure helpers for decoding daemon history and
//! formatting it for the panel and the notification-center view.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use zbus::wire::OwnedVariant;

use super::Snapshot;

/// One notification entry (D11b, D14): the fields both dunst and mako
/// expose, normalized across the two daemons' dict shapes. Serializable
/// for the daemon-side history store (D15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub(super) summary: String,
    pub(super) body: String,
    pub(super) app: String,
    /// Icon: a theme icon name or a file path, depending on the daemon.
    pub(super) icon: String,
    /// Daemon-scoped id, where the daemon exposes one (dunst i32, mako u32).
    pub(super) id: Option<i64>,
    /// µs since the epoch (dunst only; mako has no timestamps).
    pub(super) time_us: Option<i64>,
    pub(super) urgency: Urgency,
}

impl Entry {
    /// Stable identity across polls (D14): the daemon id when present,
    /// else timestamp + summary. Drives read/unread and selection.
    pub(super) fn key(&self) -> EntryKey {
        EntryKey {
            id: self.id,
            time_us: self.time_us,
            summary: self.summary.clone(),
        }
    }

    /// Fingerprint (D15): FNV-1a 64 over the identifying fields,
    /// NUL-separated, used to dedup the history store and to address an
    /// entry for dismissal. The backend name is deliberately excluded —
    /// the fields alone disambiguate dunst from mako (dunst carries a
    /// timestamp), and a backend switch then keeps the same notification
    /// dismissible.
    pub(super) fn fingerprint(&self) -> u64 {
        fn feed(h: &mut u64, bytes: &[u8]) {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x100000001b3);
            }
            // NUL separator so field boundaries cannot be shifted around.
            *h ^= 0;
            *h = h.wrapping_mul(0x100000001b3);
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        feed(&mut h, self.summary.as_bytes());
        feed(&mut h, self.body.as_bytes());
        feed(&mut h, self.app.as_bytes());
        feed(&mut h, &self.id.map_or([0u8; 8], i64::to_le_bytes));
        feed(&mut h, &self.time_us.map_or([0u8; 8], i64::to_le_bytes));
        h
    }
}

/// Notification urgency (D14): dunst reports a string, mako a byte.
/// `NONE`/`UNDEF`/unknown values normalize to [`Urgency::Normal`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Urgency {
    /// Low-urgency notifications are dimmed in the view.
    Low,
    /// The default; no accent.
    #[default]
    Normal,
    /// Critical notifications get a red accent.
    Critical,
}

/// Identity of an entry across polls (D14); see [`Entry::key`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EntryKey {
    pub(super) id: Option<i64>,
    pub(super) time_us: Option<i64>,
    pub(super) summary: String,
}

impl Hash for Entry {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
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
        /// Currently displayed notifications, parsed in full (D16): mako
        /// lists them (unlike dunst, which exposes only a count), so they
        /// carry the app name needed to filter the bell badge by mute.
        displayed: Vec<Entry>,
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
            Self::Dunst { displayed, .. } => *displayed,
            Self::Mako { displayed, .. } => displayed.len() as u32,
            _ => 0,
        }
    }

    /// The bell badge count (D16): displayed notifications excluding
    /// muted apps. Mako lists its displayed notifications, so muting can
    /// filter them; dunst only exposes a `displayedLength` count that is
    /// not attributable per app, so its badge passes through unfiltered —
    /// the same daemon asymmetry as D15's dismiss.
    pub(super) fn badged_displayed(&self, muted: &HashSet<String>) -> u32 {
        match self {
            Self::Dunst { displayed, .. } => *displayed,
            Self::Mako { displayed, .. } => {
                displayed.iter().filter(|e| !muted.contains(&e.app)).count() as u32
            }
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

/// Read an i32 field from a dunst history entry (D14: `id`).
pub(super) fn dict_i32(d: &HashMap<String, OwnedVariant>, key: &str) -> Option<i32> {
    d.get(key).and_then(|v| v.downcast_ref::<i32>().ok())
}

/// Read a u32 field from a mako history entry (D14: `id`).
pub(super) fn dict_u32(d: &HashMap<String, OwnedVariant>, key: &str) -> Option<u32> {
    d.get(key).and_then(|v| v.downcast_ref::<u32>().ok())
}

/// Read a u8 (byte) field from a mako history entry (D14: `urgency`).
pub(super) fn dict_u8(d: &HashMap<String, OwnedVariant>, key: &str) -> Option<u8> {
    d.get(key).and_then(|v| v.downcast_ref::<u8>().ok())
}

/// Parse dunst's urgency string (D14).
pub(super) fn urgency_from_dunst_str(s: &str) -> Urgency {
    match s {
        "LOW" => Urgency::Low,
        "CRITICAL" => Urgency::Critical,
        _ => Urgency::Normal,
    }
}

/// Parse mako's urgency byte (D14): 0 low, 1 normal, 2 critical.
pub(super) fn urgency_from_byte(b: u8) -> Urgency {
    match b {
        0 => Urgency::Low,
        2 => Urgency::Critical,
        _ => Urgency::Normal,
    }
}

/// Trailing punctuation trimmed from a detected URL (D16): sentence
/// structure that is almost never part of the link. The trim is greedy
/// (`…path_(x)` loses its closing paren) — links with trailing
/// punctuation are rare enough that the simple rule wins.
pub(super) fn collect_urls(text: &str) -> Vec<String> {
    const SCHEMES: [&str; 2] = ["http://", "https://"];
    const TRIM: &[char] = &['.', ',', '!', '?', ';', ':', ')', ']', '}', '\''];
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut urls: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Slicing requires a char boundary: stepping one byte at a time
        // can land mid-rune (e.g. inside `·`) — step past it.
        if !text.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let Some(scheme_len) = SCHEMES
            .iter()
            .find_map(|s| lower[i..].starts_with(s).then_some(s.len()))
        else {
            i += 1;
            continue;
        };
        let start = i;
        // A URL token runs to the next ASCII whitespace.
        let token_end = (start + scheme_len..bytes.len())
            .find(|&b| bytes[b].is_ascii_whitespace())
            .unwrap_or(bytes.len());
        i = token_end;
        // A URL must start a token: a preceding alphanumeric glues it to
        // another word (`xhttp://`, `seehttps://`) — not a URL.
        if start > 0 && bytes[start - 1].is_ascii_alphanumeric() {
            continue;
        }
        let mut token = &text[start..token_end];
        // Trim trailing sentence punctuation, then reject a bare scheme
        // (`https://` alone, or `https://.` which trims back to one).
        token = token.trim_end_matches(TRIM);
        if token.len() <= scheme_len {
            continue;
        }
        if !urls.iter().any(|u| u == token) {
            urls.push(token.to_string());
        }
    }
    urls
}

/// The URLs a notification carries (D16): the summary's when it has any,
/// else the body's. Drives the single-URL row click and the row menu's
/// "Open link".
pub(super) fn entry_urls(entry: &Entry) -> Vec<String> {
    let urls = collect_urls(&entry.summary);
    if urls.is_empty() {
        collect_urls(&entry.body)
    } else {
        urls
    }
}

/// The local calendar day of a µs timestamp as a julian day number
/// (D14). DST-safe: `g_date_set_time_t` resolves the local date from
/// the instant, so day boundaries follow the local calendar.
pub(super) fn local_day_julian(time_us: i64) -> Option<i32> {
    let mut d = glib::Date::from_julian(1).ok()?;
    d.set_time(time_us.div_euclid(1_000_000)).ok()?;
    Some(d.julian() as i32)
}

/// The julian day of the local calendar day before `now_us` (D14).
pub(super) fn yesterday_julian(now_us: i64) -> Option<i32> {
    let today = local_day_julian(now_us)?;
    let mut d = glib::Date::from_julian(u32::try_from(today).ok()?).ok()?;
    d.subtract_days(1).ok()?;
    Some(d.julian() as i32)
}

/// Human label for the local day of a timestamp (D14): "Today",
/// "Yesterday", or a date like "Dec 30, 2026".
pub(super) fn day_label(time_us: i64, now_us: i64) -> Option<String> {
    let day = local_day_julian(time_us)?;
    if Some(day) == local_day_julian(now_us) {
        return Some("Today".to_string());
    }
    if Some(day) == yesterday_julian(now_us) {
        return Some("Yesterday".to_string());
    }
    let dt = glib::DateTime::from_unix_local(time_us.div_euclid(1_000_000)).ok()?;
    dt.format("%b %-d, %Y").map(|s| s.to_string()).ok()
}

/// A run of entries sharing a day label (D14). `label: None` means the
/// backend has no timestamps at all (mako) — render the group flat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DayGroup {
    pub(super) label: Option<String>,
    /// Indices into the input slice, newest first.
    pub(super) items: Vec<usize>,
}

/// Group entries by local day (D14). Entries without a timestamp fall
/// into a trailing "Earlier" group; if no entry has one, the whole list
/// is a single unlabelled group.
pub(super) fn group_by_day(entries: &[Entry], now_us: i64) -> Vec<DayGroup> {
    if entries.is_empty() {
        return Vec::new();
    }
    if entries.iter().all(|e| e.time_us.is_none()) {
        return vec![DayGroup {
            label: None,
            items: (0..entries.len()).collect(),
        }];
    }
    let mut groups: Vec<DayGroup> = Vec::new();
    let mut earlier: Vec<usize> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let Some(label) = e.time_us.and_then(|t| day_label(t, now_us)) else {
            earlier.push(i);
            continue;
        };
        match groups.last_mut() {
            Some(g) if g.label.as_deref() == Some(label.as_str()) => g.items.push(i),
            _ => groups.push(DayGroup {
                label: Some(label),
                items: vec![i],
            }),
        }
    }
    if !earlier.is_empty() {
        groups.push(DayGroup {
            label: Some("Earlier".to_string()),
            items: earlier,
        });
    }
    groups
}

/// Coarse relative time for the timestamp tooltip (D14).
pub(super) fn relative_us(now_us: i64, then_us: i64) -> String {
    let secs = now_us.saturating_sub(then_us).div_euclid(1_000_000);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

/// Case-insensitive substring match on summary, body, and app (D14).
pub(super) fn matches_filter(entry: &Entry, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let f = filter.to_lowercase();
    entry.summary.to_lowercase().contains(&f)
        || entry.body.to_lowercase().contains(&f)
        || entry.app.to_lowercase().contains(&f)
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
            // D15: the count is the history store's, so it survives a
            // daemon restart and reflects per-item dismissals.
            snap.history.len()
        ),
    }
}
