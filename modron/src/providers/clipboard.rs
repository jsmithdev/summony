//! Clipboard provider (C7): `cliphist list` history as "Copy {snippet}"
//! items; degrades to the current clipboard when cliphist is not
//! installed.
//!
//! The history is cached in the background ([`ClipboardProvider::watch`])
//! so queries never spawn a subprocess; activating a history item
//! decodes the full entry via `cliphist decode` (C7). Both cliphist
//! implementations are supported — the Rust one honours `--json`, the
//! Go one ignores it and prints `id<TAB>text` lines ([`parse_clips`]).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nucleo::Matcher;
use serde::Deserialize;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::fuzzy;
use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "clipboard";

/// Subprocess timeout for `cliphist list` (C1: slow class).
const CLIPHIST_TIMEOUT: Duration = Duration::from_secs(1);

/// How often the background watcher refreshes the history cache.
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Max wait for the watcher's first load on a cold cache before falling
/// back to a direct `cliphist list` (still within the 1 s slow budget).
const COLD_WAIT: Duration = Duration::from_millis(500);

/// Snippet length for item titles (C7).
const SNIPPET_LEN: usize = 80;

/// Recent history items shown for an empty query (C7).
const RECENT_LIMIT: usize = 10;

/// Score for the current-clipboard item: above any nucleo score so it
/// always leads (C7: the current clipboard item comes first).
const CURRENT_SCORE: f64 = 10_000.0;

/// Source of the current clipboard contents (C7).
///
/// The daemon implements this with a GDK-backed cache so the engine
/// stays GTK-free.
pub trait ClipboardSource: Send + Sync {
    /// The current clipboard text, if any.
    fn current(&self) -> Option<String>;
}

/// One cliphist history entry.
#[derive(Debug, Clone, Deserialize)]
struct Clip {
    #[serde(default)]
    id: String,
    text: String,
}

/// Clipboard provider (C7).
pub struct ClipboardProvider {
    cliphist: Option<PathBuf>,
    source: Arc<dyn ClipboardSource>,
    /// History cache; `None` until the first load completes.
    cache: Arc<Mutex<Option<Vec<Clip>>>>,
    /// Signalled whenever the cache is (re)populated.
    loaded: Arc<Notify>,
}

impl ClipboardProvider {
    /// Build the provider. `cliphist` is `None` when the binary is not on
    /// PATH — the provider degrades to the current clipboard only (C7).
    pub fn new(cliphist: Option<PathBuf>, source: Arc<dyn ClipboardSource>) -> Arc<Self> {
        if cliphist.is_none() {
            info!("clipboard: cliphist not found — degrading to current clipboard only");
        }
        Arc::new(Self {
            cliphist,
            source,
            cache: Arc::new(Mutex::new(None)),
            loaded: Arc::new(Notify::new()),
        })
    }

    /// One-line snippet for a title: first line, trimmed, ≤ 80 chars.
    pub fn snippet(text: &str) -> String {
        let line = text.lines().next().unwrap_or("").trim();
        let total = line.chars().count();
        let taken: String = line.chars().take(SNIPPET_LEN).collect();
        if total > SNIPPET_LEN {
            format!("{taken}…")
        } else {
            taken
        }
    }

    /// The current-clipboard item: the full text is already in memory,
    /// so it copies directly (no `cliphist decode` round-trip).
    fn current_item(&self, text: &str) -> Item {
        let mut item = Item::new(
            "clip:current",
            format!("Copy {}", Self::snippet(text)),
            Action::CopyText(text.to_string()),
        );
        item.score = CURRENT_SCORE;
        item.provider = ID.to_string();
        item
    }

    /// One history item: the full text is decoded via `cliphist decode`
    /// when the user activates it (C7).
    fn clip_item(&self, id: &str, text: &str, score: f64) -> Item {
        let mut item = Item::new(
            format!("clip:{id}"),
            format!("Copy {}", Self::snippet(text)),
            Action::CopyClip { id: id.to_string() },
        );
        item.score = score;
        item.provider = ID.to_string();
        item
    }

    /// `cliphist list --json` → history, newest first.
    ///
    /// The Rust cliphist honours `--json`; the Go cliphist silently
    /// ignores it and prints `id<TAB>text` lines — [`parse_clips`] handles
    /// both. List text may be truncated (Go: 100 chars); that only limits
    /// matching and titles, since activation decodes the full entry.
    async fn load_history(&self) -> Vec<Clip> {
        let Some(bin) = &self.cliphist else {
            return Vec::new();
        };
        let output = match tokio::time::timeout(
            CLIPHIST_TIMEOUT,
            tokio::process::Command::new(bin)
                .args(["list", "--json"])
                .output(),
        )
        .await
        {
            Ok(Ok(output)) => output,
            Ok(Err(e)) => {
                debug!("cliphist list failed: {e}");
                return Vec::new();
            }
            Err(_) => {
                warn!("cliphist list timed out");
                return Vec::new();
            }
        };
        if !output.status.success() {
            debug!("cliphist list exited with {}", output.status);
            return Vec::new();
        }
        parse_clips(&String::from_utf8_lossy(&output.stdout))
    }

    /// History from the cache; on a cold cache waits briefly for the
    /// watcher's first load, then falls back to a direct `cliphist list`
    /// (covers use without a watcher, e.g. tests).
    async fn history(&self) -> Vec<Clip> {
        if let Some(clips) = self.cached() {
            return clips;
        }
        if self.cliphist.is_none() {
            return Vec::new();
        }
        let notified = self.loaded.notified();
        tokio::select! {
            _ = notified => {
                if let Some(clips) = self.cached() {
                    return clips;
                }
            }
            _ = tokio::time::sleep(COLD_WAIT) => {}
        }
        self.load_history().await
    }

    fn cached(&self) -> Option<Vec<Clip>> {
        self.cache.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Keep the history cache fresh in the background (M2): load now,
    /// refresh every [`REFRESH_INTERVAL`].
    pub async fn watch(self: &Arc<Self>, cancel: CancellationToken) {
        if self.cliphist.is_none() {
            return;
        }
        info!("clipboard: watching history (refresh every 30 s)");
        loop {
            let clips = self.load_history().await;
            *self.cache.lock().unwrap_or_else(|p| p.into_inner()) = Some(clips);
            self.loaded.notify_waiters();
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(REFRESH_INTERVAL) => {}
            }
        }
    }
}

/// Parse `cliphist list` output: a JSON array, one JSON object per line
/// (Rust cliphist `--json`), or `id<TAB>text` lines (Go cliphist, which
/// ignores `--json`). Malformed entries are skipped, never fatal.
fn parse_clips(stdout: &str) -> Vec<Clip> {
    if let Ok(clips) = serde_json::from_str::<Vec<Clip>>(stdout) {
        return clips.into_iter().filter(|c| !c.text.is_empty()).collect();
    }
    stdout
        .lines()
        .filter_map(|line| {
            if let Ok(clip) = serde_json::from_str::<Clip>(line) {
                return (!clip.text.is_empty()).then_some(clip);
            }
            line.split_once('\t')
                .filter(|(id, text)| !id.is_empty() && !text.is_empty())
                .map(|(id, text)| Clip {
                    id: id.to_string(),
                    text: text.to_string(),
                })
        })
        .collect()
}

impl Provider for ClipboardProvider {
    fn id(&self) -> &str {
        ID
    }

    /// Spawns `cliphist` unless degraded (C1: slow class).
    fn speed(&self) -> Speed {
        if self.cliphist.is_some() {
            Speed::Slow
        } else {
            Speed::Fast
        }
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            // The apps provider owns the empty-query default view (D4);
            // the clipboard answers only when routed here via `:` (C9).
            if query.is_empty() && query.target.as_deref() != Some(ID) {
                return Vec::new();
            }

            let mut items: Vec<Item> = Vec::new();
            // Texts already shown — dedupes the history against the
            // current clipboard (the two may carry different actions).
            let mut seen: HashSet<String> = HashSet::new();

            // The current clipboard always leads (C7).
            if let Some(text) = self.source.current()
                && !text.is_empty()
            {
                items.push(self.current_item(&text));
                seen.insert(text);
            }

            let history = self.history().await;
            if cancel.is_cancelled() {
                return items;
            }

            if query.is_empty() {
                // Top recent items, newest first (C7).
                for (i, clip) in history.into_iter().take(RECENT_LIMIT).enumerate() {
                    if seen.insert(clip.text.clone()) {
                        let score = (RECENT_LIMIT - i) as f64;
                        items.push(self.clip_item(&clip.id, &clip.text, score));
                    }
                }
                return items;
            }

            let mut matcher = Matcher::default();
            let mut buf = Vec::new();
            let mut scored: Vec<(u32, Clip)> = Vec::new();
            for clip in history {
                if let Some(score) = fuzzy::score(&mut matcher, &query.text, &clip.text, &mut buf) {
                    scored.push((score, clip));
                }
            }
            scored.sort_by_key(|b| std::cmp::Reverse(b.0));
            for (score, clip) in scored {
                if seen.insert(clip.text.clone()) {
                    items.push(self.clip_item(&clip.id, &clip.text, score as f64));
                }
            }
            items
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;

    struct MockSource {
        text: Option<String>,
    }

    impl ClipboardSource for MockSource {
        fn current(&self) -> Option<String> {
            self.text.clone()
        }
    }

    fn provider(cliphist: Option<PathBuf>, current: Option<&str>) -> Arc<ClipboardProvider> {
        let source: Arc<dyn ClipboardSource> = Arc::new(MockSource {
            text: current.map(str::to_string),
        });
        ClipboardProvider::new(cliphist, source)
    }

    fn query(text: &str) -> Query {
        Query::parse(text, &crate::query::PrefixMap::default_walker())
    }

    /// Pre-populate the history cache (skips the subprocess path).
    fn seed(provider: &ClipboardProvider, clips: Vec<Clip>) {
        *provider.cache.lock().unwrap() = Some(clips);
    }

    #[test]
    fn snippet_truncates_first_line() {
        assert_eq!(ClipboardProvider::snippet("hello"), "hello");
        assert_eq!(ClipboardProvider::snippet("  hello  "), "hello");
        assert_eq!(ClipboardProvider::snippet("first\nsecond"), "first");
        let long = "x".repeat(100);
        let snippet = ClipboardProvider::snippet(&long);
        assert_eq!(snippet.chars().count(), SNIPPET_LEN + 1);
        assert!(snippet.ends_with('…'));
        assert_eq!(ClipboardProvider::snippet(""), "");
    }

    #[test]
    fn parses_json_lines_and_arrays() {
        let lines = "{\"id\":\"1\",\"text\":\"one\"}\nnot json\n{\"id\":\"2\",\"text\":\"two\"}\n";
        let clips = parse_clips(lines);
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].id, "1");
        assert_eq!(clips[1].text, "two");

        let array = r#"[{"id":"3","text":"three"},{"id":"4","text":""}]"#;
        let clips = parse_clips(array);
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].id, "3");

        assert!(parse_clips("garbage").is_empty());
    }

    #[test]
    fn parses_tab_separated_lines() {
        // Go cliphist: `id<TAB>text`, newest first, no `--json` support.
        let out = "3\tthird entry\n2\tsecond entry\n1\tfirst entry\n";
        let clips = parse_clips(out);
        assert_eq!(clips.len(), 3);
        assert_eq!(clips[0].id, "3");
        assert_eq!(clips[0].text, "third entry");
        assert_eq!(clips[2].id, "1");

        // Tabs inside the text are preserved (the id is the first field).
        let clips = parse_clips("7\ta\tb c\n");
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].id, "7");
        assert_eq!(clips[0].text, "a\tb c");

        // Missing id or text, and tab-less lines, are skipped.
        assert!(parse_clips("\tmissing id\nno tab\n").is_empty());
    }

    #[test]
    fn history_items_carry_copy_clip_action() {
        let provider = provider(None, Some("current text"));
        seed(
            &provider,
            vec![
                Clip {
                    id: "2".into(),
                    text: "second entry".into(),
                },
                Clip {
                    id: "1".into(),
                    text: "first entry".into(),
                },
            ],
        );
        let items = provider
            .search(&query(":"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[0].action, Action::CopyText(t) if t == "current text"));
        assert!(matches!(&items[1].action, Action::CopyClip { id } if id == "2"));
        assert!(matches!(&items[2].action, Action::CopyClip { id } if id == "1"));
    }

    #[test]
    fn history_dedupes_against_current_clipboard() {
        let provider = provider(None, Some("same text"));
        seed(
            &provider,
            vec![Clip {
                id: "1".into(),
                text: "same text".into(),
            }],
        );
        let items = provider
            .search(&query(":"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 1);
        assert!(matches!(&items[0].action, Action::CopyText(_)));
    }

    #[tokio::test]
    async fn load_history_reads_go_cliphist_output() {
        // A fake cliphist emitting Go-style tab output.
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("cliphist");
        std::fs::write(
            &bin,
            "#!/bin/sh\nprintf '2\\tsecond entry\\n1\\tfirst entry\\n'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let provider = provider(Some(bin), None);
        let clips = provider.load_history().await;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].id, "2");
        assert_eq!(clips[0].text, "second entry");
    }

    #[test]
    fn degraded_mode_shows_current_only() {
        let provider = provider(None, Some("only clip"));
        let items = provider
            .search(&query(":"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Copy only clip");
        assert!(matches!(&items[0].action, Action::CopyText(t) if t == "only clip"));
    }

    #[test]
    fn unprefixed_empty_query_is_silent() {
        // The apps provider owns the default view (D4); an unprefixed
        // empty query must not surface clipboard items.
        let provider = provider(None, Some("some clip"));
        let items = provider
            .search(&query(""), CancellationToken::new())
            .block_on();
        assert!(items.is_empty());
    }

    #[tokio::test]
    async fn current_clipboard_leads_results() {
        // No cliphist binary → history is empty; the current clipboard
        // must still come first for both empty and non-empty queries.
        let provider = provider(None, Some("current text"));
        let empty = provider.search(&query(":"), CancellationToken::new()).await;
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].id, "clip:current");

        let text = provider
            .search(&query(":current"), CancellationToken::new())
            .await;
        assert_eq!(text.len(), 1);
        assert_eq!(text[0].id, "clip:current");
    }
}
