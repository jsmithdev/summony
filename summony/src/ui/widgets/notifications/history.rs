//! Daemon-side notification history store (D15): persists what the
//! notification widget has seen so history survives daemon restarts,
//! independent of how much history the daemon itself keeps.
//!
//! One process-wide store ([`shared`]) — the dock panel and the main view
//! poll independently (D13 amendment), so the store must be shared or
//! per-item dismissals would diverge between them. Persistence is JSON at
//! `~/.local/state/summony/notifications.json`, written atomically
//! (temp + rename, same pattern as the usage stats); a missing or corrupt
//! file starts fresh.
//!
//! Retention: at most `cap` entries (config-driven,
//! `notification_history_cap`); the oldest are dropped when the cap is
//! exceeded. Per-item dismissal is a local hide ([`HistoryStore::
//! mark_dismissed`]); the remote part (mako `DismissNotifications`) is
//! best-effort and lives in `actions.rs` — dunst has no per-entry op, so
//! on dunst the hide is purely local (documented asymmetry).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use super::state::Entry;

/// Store location: `~/.local/state/summony/notifications.json` (D15).
pub(super) fn default_path() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("summony")
        .join("notifications.json")
}

/// One persisted notification (D15): the entry plus the store's own
/// bookkeeping.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredEntry {
    entry: Entry,
    /// µs since the epoch at first observation — the sort key for
    /// entries without a daemon timestamp (mako).
    observed_us: i64,
    /// Dismissed by the user; hidden from [`HistoryStore::merged`].
    dismissed: bool,
}

/// Sort key (D15): the daemon timestamp when present, else the
/// first-observed time.
fn sort_key(s: &StoredEntry) -> i64 {
    s.entry.time_us.unwrap_or(s.observed_us)
}

struct HistoryData {
    entries: Vec<StoredEntry>,
    /// Fingerprints of the stored entries — the ingest dedup set.
    fps: HashSet<u64>,
}

/// The notification history store (D15). Interior mutability behind one
/// mutex; the lock is never held across an await point.
pub(super) struct HistoryStore {
    path: PathBuf,
    cap: AtomicUsize,
    /// Bumped on every change so consumers can skip re-rendering when
    /// nothing moved. Starts at 1 so the first sync always pulls.
    generation: AtomicU64,
    inner: Mutex<HistoryData>,
}

impl HistoryStore {
    /// Load the store from `path`; a missing or corrupt file starts fresh.
    pub(super) fn load(path: PathBuf, cap: usize) -> Self {
        let entries: Vec<StoredEntry> = match std::fs::read_to_string(&path) {
            Ok(data) => match serde_json::from_str(&data) {
                Ok(entries) => entries,
                Err(e) => {
                    warn!(
                        "notification history at {} unreadable, starting fresh: {e}",
                        path.display()
                    );
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                warn!("cannot read notification history {}: {e}", path.display());
                Vec::new()
            }
        };
        let store = Self {
            path,
            cap: AtomicUsize::new(cap),
            generation: AtomicU64::new(1),
            inner: Mutex::new(HistoryData {
                entries,
                fps: HashSet::new(),
            }),
        };
        // Enforce the cap on load (the configured cap may have shrunk
        // across restarts). Not flushed: the next change persists it.
        {
            let mut data = store.lock();
            store.truncate_to_cap(&mut data);
            data.fps = data.entries.iter().map(|s| s.entry.fingerprint()).collect();
        }
        store
    }

    /// Ingest the daemon's current history (D15): upsert by fingerprint,
    /// append what is new, enforce the cap, bump the generation, and
    /// flush when anything changed. Returns whether the store changed —
    /// idempotent for repeated polls, so the two pollers can both call it.
    pub(super) fn ingest(&self, entries: &[Entry]) -> bool {
        let now_us = now_us();
        let mut data = self.lock();
        let mut changed = false;
        for entry in entries {
            let fp = entry.fingerprint();
            if !data.fps.insert(fp) {
                continue;
            }
            data.entries.push(StoredEntry {
                entry: entry.clone(),
                observed_us: now_us,
                dismissed: false,
            });
            changed = true;
        }
        if changed {
            self.truncate_to_cap(&mut data);
            data.fps = data.entries.iter().map(|s| s.entry.fingerprint()).collect();
        }
        drop(data);
        if changed {
            self.generation.fetch_add(1, Ordering::Relaxed);
            self.flush();
            true
        } else {
            false
        }
    }

    /// The merged history for display (D15): non-dismissed entries,
    /// newest first (daemon timestamp, else first-observed time).
    pub(super) fn merged(&self) -> Vec<Entry> {
        let data = self.lock();
        let mut stored: Vec<&StoredEntry> = data.entries.iter().filter(|s| !s.dismissed).collect();
        stored.sort_by_key(|s| std::cmp::Reverse(sort_key(s)));
        stored.into_iter().map(|s| s.entry.clone()).collect()
    }

    /// Mark one entry dismissed (D15): hidden from [`HistoryStore::merged`]
    /// from here on. Returns whether anything changed.
    pub(super) fn mark_dismissed(&self, fp: u64) -> bool {
        let mut data = self.lock();
        let Some(stored) = data
            .entries
            .iter_mut()
            .find(|s| s.entry.fingerprint() == fp)
        else {
            return false;
        };
        if stored.dismissed {
            return false;
        }
        stored.dismissed = true;
        drop(data);
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.flush();
        true
    }

    /// Wipe the store (D15): user intent to erase the record — used when
    /// the daemon's own history was cleared.
    pub(super) fn clear(&self) {
        let mut data = self.lock();
        data.entries.clear();
        data.fps.clear();
        drop(data);
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.flush();
    }

    /// Apply a new retention cap (D15): truncate, bump the generation,
    /// and flush when entries were dropped.
    pub(super) fn set_cap(&self, cap: usize) {
        self.cap.store(cap, Ordering::Relaxed);
        let mut data = self.lock();
        let before = data.entries.len();
        self.truncate_to_cap(&mut data);
        let changed = data.entries.len() != before;
        if changed {
            data.fps = data.entries.iter().map(|s| s.entry.fingerprint()).collect();
        }
        drop(data);
        if changed {
            self.generation.fetch_add(1, Ordering::Relaxed);
            self.flush();
        }
    }

    /// The current generation (D15): consumers re-read [`HistoryStore::
    /// merged`] only when it changed.
    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Drop the oldest entries beyond the retention cap. The caller holds
    /// the lock; the stored list is kept sorted newest first afterwards.
    fn truncate_to_cap(&self, data: &mut HistoryData) {
        let cap = self.cap.load(Ordering::Relaxed);
        if data.entries.len() <= cap {
            return;
        }
        data.entries.sort_by_key(|s| std::cmp::Reverse(sort_key(s)));
        data.entries.truncate(cap);
    }

    /// Write the current snapshot: temp file + atomic rename (D15).
    fn flush(&self) {
        let data = self.lock();
        let result = (|| -> Result<(), String> {
            let json = serde_json::to_vec(&data.entries).map_err(|e| e.to_string())?;
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let tmp = self.path.with_extension("json.tmp");
            std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?; // atomic on POSIX
            Ok(())
        })();
        if let Err(e) = result {
            warn!("failed to persist notification history: {e}");
        }
    }

    fn lock(&self) -> MutexGuard<'_, HistoryData> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

static SHARED: OnceLock<Arc<HistoryStore>> = OnceLock::new();

/// The process-wide store (D15): every notif widget instance (dock panel
/// and main view) shares it, so dismissals and retention agree. Bootstraps
/// with the default cap; the daemon applies the configured cap right away
/// (`set_cap`).
pub(super) fn shared() -> Arc<HistoryStore> {
    SHARED
        .get_or_init(|| {
            Arc::new(HistoryStore::load(
                default_path(),
                crate::config::DEFAULT_NOTIFICATION_HISTORY_CAP,
            ))
        })
        .clone()
}

/// Apply the configured retention cap (D15) to the process-wide store.
/// Crate-visible: re-exported as `set_history_cap` for the daemon.
pub(crate) fn set_cap(cap: usize) {
    shared().set_cap(cap);
}

/// Current time in µs since the epoch (D15).
fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::notifications::state::Urgency;

    fn entry(summary: &str, time_us: Option<i64>) -> Entry {
        Entry {
            summary: summary.into(),
            body: String::new(),
            app: "app".into(),
            icon: String::new(),
            id: None,
            time_us,
            urgency: Urgency::Normal,
        }
    }

    fn store(cap: usize) -> (tempfile::TempDir, Arc<HistoryStore>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notifications.json");
        (dir, Arc::new(HistoryStore::load(path, cap)))
    }

    #[test]
    fn ingest_dedups_by_fingerprint() {
        let (_dir, s) = store(100);
        assert!(s.ingest(&[entry("a", Some(1)), entry("b", Some(2))]));
        // Same entries again (the second poller, or the next poll): no change.
        assert!(!s.ingest(&[entry("a", Some(1)), entry("b", Some(2))]));
        assert_eq!(s.merged().len(), 2);
        // A changed body is a new entry, not an update.
        let mut changed = entry("a", Some(1));
        changed.body = "different".into();
        assert!(s.ingest(std::slice::from_ref(&changed)));
        assert_eq!(s.merged().len(), 3);
    }

    #[test]
    fn cap_truncates_oldest() {
        let (_dir, s) = store(3);
        s.ingest(&[
            entry("a", Some(30)),
            entry("b", Some(20)),
            entry("c", Some(10)),
        ]);
        assert_eq!(s.merged().len(), 3);
        s.ingest(&[entry("d", Some(40))]);
        let merged = s.merged();
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].summary, "d");
        assert!(
            !merged.iter().any(|e| e.summary == "c"),
            "oldest entry dropped"
        );
    }

    #[test]
    fn set_cap_truncates_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notifications.json");
        let s = HistoryStore::load(path.clone(), 100);
        s.ingest(&[
            entry("a", Some(30)),
            entry("b", Some(20)),
            entry("c", Some(10)),
        ]);
        let before = s.generation();
        s.set_cap(2);
        assert_eq!(s.merged().len(), 2);
        assert!(s.generation() > before);
        // The truncation is on disk: a reload sees the capped store.
        let reloaded = HistoryStore::load(path, 100);
        assert_eq!(reloaded.merged().len(), 2);
    }

    #[test]
    fn dismissed_entries_are_hidden() {
        let (_dir, s) = store(100);
        let a = entry("a", Some(10));
        let b = entry("b", Some(20));
        s.ingest(&[a.clone(), b.clone()]);
        assert!(s.mark_dismissed(a.fingerprint()));
        assert!(
            !s.mark_dismissed(a.fingerprint()),
            "second dismiss is a no-op"
        );
        let merged = s.merged();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].summary, "b");
        // The hide survives a restart.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notifications.json");
        let s2 = HistoryStore::load(path.clone(), 100);
        s2.ingest(&[a.clone(), b.clone()]);
        s2.mark_dismissed(a.fingerprint());
        let s3 = HistoryStore::load(path, 100);
        assert_eq!(s3.merged().len(), 1);
    }

    #[test]
    fn clear_wipes() {
        let (_dir, s) = store(100);
        s.ingest(&[entry("a", Some(1)), entry("b", Some(2))]);
        let before = s.generation();
        s.clear();
        assert!(s.merged().is_empty());
        assert!(s.generation() > before);
        // Re-ingesting after a clear starts fresh (no stale fingerprints).
        assert!(s.ingest(&[entry("a", Some(1))]));
        assert_eq!(s.merged().len(), 1);
    }

    #[test]
    fn survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notifications.json");
        let s = HistoryStore::load(path.clone(), 100);
        s.ingest(&[entry("a", Some(10)), entry("b", Some(20))]);
        // A fresh process: reload from the same file.
        let s2 = HistoryStore::load(path, 100);
        let merged = s2.merged();
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].summary, "b");
        assert_eq!(merged[1].summary, "a");
        // Idempotent re-ingest after a restart: nothing new.
        assert!(!s2.ingest(&[entry("a", Some(10)), entry("b", Some(20))]));
    }

    #[test]
    fn corrupt_file_starts_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notifications.json");
        std::fs::write(&path, "not json {").unwrap();
        let s = HistoryStore::load(path.clone(), 100);
        assert!(s.merged().is_empty());
        // Recovery: ingesting rewrites the file.
        assert!(s.ingest(&[entry("a", Some(1))]));
        let data = std::fs::read_to_string(&path).unwrap();
        assert!(data.contains("\"a\""));
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn merged_sorts_newest_first() {
        let (_dir, s) = store(100);
        // Dunst entries carry daemon timestamps: order by those.
        s.ingest(&[entry("old", Some(10)), entry("new", Some(30))]);
        let merged = s.merged();
        assert_eq!(merged[0].summary, "new");
        assert_eq!(merged[1].summary, "old");
        // Mako entries have no timestamps: order by first-observed time,
        // so the entry observed later sorts first.
        let (_dir2, s2) = store(100);
        s2.ingest(&[entry("first", None)]);
        std::thread::sleep(std::time::Duration::from_millis(2));
        s2.ingest(&[entry("second", None)]);
        let merged = s2.merged();
        assert_eq!(merged[0].summary, "second");
        assert_eq!(merged[1].summary, "first");
    }
}
