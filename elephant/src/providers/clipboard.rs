//! Clipboard provider (C7): `cliphist list --json` history as
//! "Copy {snippet}" items; degrades to the current clipboard when
//! cliphist is not installed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nucleo::Matcher;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::fuzzy;
use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "clipboard";

/// Subprocess timeout for `cliphist list --json` (C1: slow class).
const CLIPHIST_TIMEOUT: Duration = Duration::from_secs(1);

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
#[derive(Debug, Deserialize)]
struct Clip {
    #[serde(default)]
    id: String,
    text: String,
}

/// Clipboard provider (C7).
pub struct ClipboardProvider {
    cliphist: Option<PathBuf>,
    source: Arc<dyn ClipboardSource>,
}

impl ClipboardProvider {
    /// Build the provider. `cliphist` is `None` when the binary is not on
    /// PATH — the provider degrades to the current clipboard only (C7).
    pub fn new(cliphist: Option<PathBuf>, source: Arc<dyn ClipboardSource>) -> Arc<Self> {
        if cliphist.is_none() {
            info!("clipboard: cliphist not found — degrading to current clipboard only");
        }
        Arc::new(Self { cliphist, source })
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

    fn clip_item(&self, id: &str, text: &str, score: f64) -> Item {
        let mut item = Item::new(
            format!("clip:{id}"),
            format!("Copy {}", Self::snippet(text)),
            Action::CopyText(text.to_string()),
        );
        item.score = score;
        item.provider = ID.to_string();
        item
    }

    /// `cliphist list --json` → history, newest first.
    async fn history(&self) -> Vec<Clip> {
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
}

/// Parse cliphist `--json` output: a JSON array or one object per line.
/// Malformed entries are skipped, never fatal.
fn parse_clips(stdout: &str) -> Vec<Clip> {
    if let Ok(clips) = serde_json::from_str::<Vec<Clip>>(stdout) {
        return clips.into_iter().filter(|c| !c.text.is_empty()).collect();
    }
    stdout
        .lines()
        .filter_map(|line| {
            serde_json::from_str::<Clip>(line)
                .ok()
                .filter(|c| !c.text.is_empty())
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

            // The current clipboard always leads (C7), deduped against
            // the history below.
            if let Some(text) = self.source.current()
                && !text.is_empty()
            {
                items.push(self.clip_item("current", &text, CURRENT_SCORE));
            }

            let history = self.history().await;
            if cancel.is_cancelled() {
                return items;
            }

            let dedupe = |items: &Vec<Item>, text: &str| {
                items
                    .iter()
                    .any(|i| matches!(&i.action, Action::CopyText(t) if t == text))
            };

            if query.is_empty() {
                // Top recent items, newest first (C7).
                for (i, clip) in history.into_iter().take(RECENT_LIMIT).enumerate() {
                    if !dedupe(&items, &clip.text) {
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
                if !dedupe(&items, &clip.text) {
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
