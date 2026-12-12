//! Web search provider (C6): one "Search {engine} for {query}" item per
//! configured engine, opened in the default browser.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "web";

/// Known search engines: name → URL template with a `{query}` placeholder.
pub const ENGINES: &[(&str, &str)] = &[
    ("DuckDuckGo", "https://duckduckgo.com/?q={query}"),
    ("Google", "https://www.google.com/search?q={query}"),
    (
        "Wikipedia",
        "https://en.wikipedia.org/wiki/Special:Search?search={query}",
    ),
];

/// Web search provider (C6).
#[derive(Debug)]
pub struct WebProvider {
    engines: Vec<(&'static str, &'static str)>,
}

impl WebProvider {
    /// Build over the configured engine names (case-insensitive; unknown
    /// names are logged and skipped).
    pub fn new(names: &[String]) -> Arc<Self> {
        let mut engines = Vec::new();
        for name in names {
            match ENGINES
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(name))
            {
                Some(engine) => engines.push(*engine),
                None => warn!("web: unknown search engine {name:?} — skipping"),
            }
        }
        Arc::new(Self { engines })
    }

    /// The search URL for `query` under a template.
    pub fn url_for(template: &str, query: &str) -> String {
        template.replace("{query}", &encode_query(query))
    }
}

/// Percent-encode a query for a URL: unreserved characters stay literal,
/// everything else (including spaces) becomes `%XX`.
pub fn encode_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for byte in query.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

impl Provider for WebProvider {
    fn id(&self) -> &str {
        ID
    }

    fn speed(&self) -> Speed {
        Speed::Fast
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            if query.is_empty() {
                return Vec::new();
            }
            self.engines
                .iter()
                .map(|(name, template)| {
                    let mut item = Item::new(
                        format!("web:{name}:{}", query.text),
                        format!("Search {name} for {}", query.text),
                        Action::OpenUrl(Self::url_for(template, &query.text)),
                    );
                    item.score = 100.0;
                    item.provider = ID.to_string();
                    item
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;

    fn query(text: &str) -> Query {
        Query::parse(text, &crate::query::PrefixMap::default_walker())
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(encode_query("hello world"), "hello%20world");
        assert_eq!(encode_query("a+b=c&d"), "a%2Bb%3Dc%26d");
        assert_eq!(encode_query("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(encode_query(""), "");
    }

    #[test]
    fn resolves_engines_case_insensitively() {
        let provider = WebProvider::new(&[
            "duckduckgo".to_string(),
            "WIKIPEDIA".to_string(),
            "Bing".to_string(), // unknown → skipped
        ]);
        let items = provider
            .search(&query("@rust async"), CancellationToken::new())
            .block_on();
        assert_eq!(
            items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            vec![
                "Search DuckDuckGo for rust async",
                "Search Wikipedia for rust async"
            ]
        );
        let urls: Vec<&str> = items
            .iter()
            .filter_map(|i| match &i.action {
                Action::OpenUrl(url) => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(urls[0], "https://duckduckgo.com/?q=rust%20async");
        assert_eq!(
            urls[1],
            "https://en.wikipedia.org/wiki/Special:Search?search=rust%20async"
        );
        assert!(items.iter().all(|i| i.provider == ID));
    }

    #[test]
    fn empty_query_yields_nothing() {
        let provider = WebProvider::new(&["Google".to_string()]);
        assert!(
            provider
                .search(&query("@"), CancellationToken::new())
                .block_on()
                .is_empty()
        );
    }
}
