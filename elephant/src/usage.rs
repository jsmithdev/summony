//! Usage stats: activation counts that feed the ranking boost (C8).
//!
//! Persisted as JSON in `~/.local/state/summony/usage.json`. Writes are
//! atomic (temp file + rename) so a crash never corrupts the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::error::EngineError;

/// Default stats location: `~/.local/state/summony/usage.json` (C8).
pub fn default_path() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("summony")
        .join("usage.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct UseEntry {
    count: u64,
    /// Last activation as unix seconds (serde-friendly).
    last: u64,
}

/// Activation stats, persisted as atomic JSON (C8).
#[derive(Debug)]
pub struct UsageStats {
    path: PathBuf,
    inner: RwLock<HashMap<String, UseEntry>>,
}

impl UsageStats {
    /// Load stats from `path`; a missing or corrupt file starts fresh.
    pub fn load(path: PathBuf) -> Self {
        let inner = match std::fs::read_to_string(&path) {
            Ok(data) => match serde_json::from_str(&data) {
                Ok(map) => map,
                Err(e) => {
                    warn!(
                        "usage stats at {} unreadable, starting fresh: {e}",
                        path.display()
                    );
                    HashMap::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => {
                warn!("cannot read usage stats {}: {e}", path.display());
                HashMap::new()
            }
        };
        Self {
            path,
            inner: RwLock::new(inner),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Record an activation of `id` and persist atomically (C8).
    pub fn record(&self, id: &str) {
        let now = now_secs();
        {
            let mut map = self.inner.write().unwrap_or_else(|p| p.into_inner());
            let entry = map.entry(id.to_string()).or_insert_with(|| UseEntry {
                count: 0,
                last: now,
            });
            entry.count += 1;
            entry.last = now;
        }
        if let Err(e) = self.flush() {
            warn!("failed to persist usage stats: {e}");
        }
    }

    /// Ranking boost for `id` (C2): 0.0..=1.0.
    pub fn boost(&self, id: &str) -> f64 {
        let map = self.inner.read().unwrap_or_else(|p| p.into_inner());
        match map.get(id) {
            Some(entry) => boost(entry.count, Some(entry.last), now_secs()),
            None => 0.0,
        }
    }

    /// Activation count for `id` (tests, `summony stats`).
    pub fn count(&self, id: &str) -> u64 {
        let map = self.inner.read().unwrap_or_else(|p| p.into_inner());
        map.get(id).map(|e| e.count).unwrap_or(0)
    }

    /// Write the current snapshot: temp file + atomic rename (C8).
    fn flush(&self) -> Result<(), EngineError> {
        let map = self.inner.read().unwrap_or_else(|p| p.into_inner());
        let data = serde_json::to_vec(&*map)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &self.path)?; // atomic on POSIX
        Ok(())
    }
}

/// Pure boost computation (C2): up to 0.5 for frequency (saturating at 10
/// launches) plus up to 0.5 for recency, decaying to zero over 30 days.
pub fn boost(count: u64, last: Option<u64>, now: u64) -> f64 {
    if count == 0 {
        return 0.0;
    }
    let freq = (count.min(10) as f64 / 10.0) * 0.5;
    let recency = last
        .map(|t| (now.saturating_sub(t) as f64) / 86_400.0)
        .map(|days| (1.0 - days / 30.0).clamp(0.0, 1.0))
        .unwrap_or(0.0)
        * 0.5;
    freq + recency
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_formula() {
        let now = 1_000_000_000;
        assert_eq!(boost(0, Some(now), now), 0.0);
        // 10 launches, just now: 0.5 freq + 0.5 recency
        assert!((boost(10, Some(now), now) - 1.0).abs() < 1e-9);
        // 1 launch, just now
        assert!((boost(1, Some(now), now) - 0.55).abs() < 1e-9);
        // 10 launches, 30 days ago: recency decayed to 0
        let old = now - 30 * 86_400;
        assert!((boost(10, Some(old), now) - 0.5).abs() < 1e-9);
        // more launches → higher boost (C8: repeated launches rank higher)
        assert!(boost(5, Some(now), now) > boost(1, Some(now), now));
        // frequency saturates at 10
        assert_eq!(boost(10, Some(now), now), boost(100, Some(now), now));
    }

    #[test]
    fn record_persists_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("usage.json");
        let stats = UsageStats::load(path.clone());
        stats.record("app-a");
        stats.record("app-a");
        stats.record("app-b");
        assert_eq!(stats.count("app-a"), 2);
        assert_eq!(stats.count("app-b"), 1);

        // The file is valid JSON and no temp file is left behind.
        let data = std::fs::read_to_string(&path).unwrap();
        let map: HashMap<String, UseEntry> = serde_json::from_str(&data).unwrap();
        assert_eq!(map["app-a"].count, 2);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        let stats = UsageStats::load(path.clone());
        stats.record("app-a");
        let reloaded = UsageStats::load(path);
        assert_eq!(reloaded.count("app-a"), 1);
        assert!(reloaded.boost("app-a") > 0.0);
    }

    #[test]
    fn corrupt_file_starts_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        std::fs::write(&path, "not json {").unwrap();
        let stats = UsageStats::load(path);
        assert_eq!(stats.count("app-a"), 0);
        stats.record("app-a"); // must recover by rewriting
        assert_eq!(stats.count("app-a"), 1);
    }
}
