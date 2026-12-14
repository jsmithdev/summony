//! Query parsing and prefix routing (C9).
//!
//! A leading prefix character steers the query to a single provider
//! (Walker-style): `=` calc, `/` files, `:` clipboard, `!` command,
//! `@` web search. Unprefixed queries fan out to every enabled provider.

use std::collections::HashMap;

/// Default prefix → provider routing (C9).
pub const DEFAULT_PREFIXES: [(&str, &str); 5] = [
    ("=", "calculator"),
    ("/", "files"),
    (":", "clipboard"),
    ("!", "command"),
    ("@", "web"),
];

/// Maps a leading prefix character to a target provider id.
#[derive(Debug, Clone, Default)]
pub struct PrefixMap {
    map: HashMap<char, String>,
}

impl PrefixMap {
    /// The default Walker-style mapping (C9).
    pub fn default_walker() -> Self {
        let mut map = HashMap::new();
        for (ch, provider) in DEFAULT_PREFIXES {
            if let Some(c) = ch.chars().next() {
                map.insert(c, provider.to_string());
            }
        }
        Self { map }
    }

    /// Route `prefix` to `provider`.
    pub fn insert(&mut self, prefix: char, provider: impl Into<String>) {
        self.map.insert(prefix, provider.into());
    }

    /// The provider id a leading `ch` routes to, if any.
    pub fn target(&self, ch: char) -> Option<&str> {
        self.map.get(&ch).map(String::as_str)
    }
}

/// A parsed user query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// The raw text as typed.
    pub raw: String,
    /// The text after any prefix — what providers search.
    pub text: String,
    /// The provider id this query routes to, if a prefix was given (C9).
    pub target: Option<String>,
}

impl Query {
    /// Parse `raw` against the prefix map (C9).
    pub fn parse(raw: &str, prefixes: &PrefixMap) -> Self {
        let mut chars = raw.chars();
        match chars
            .next()
            .and_then(|first| prefixes.target(first).map(|target| (first, target)))
        {
            Some((_, target)) => Self {
                raw: raw.to_string(),
                text: chars.collect(),
                target: Some(target.to_string()),
            },
            None => Self {
                raw: raw.to_string(),
                text: raw.to_string(),
                target: None,
            },
        }
    }

    /// Whether there is no searchable text after the prefix.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprefixed_query_fans_out() {
        let q = Query::parse("firefox", &PrefixMap::default_walker());
        assert_eq!(q.text, "firefox");
        assert_eq!(q.target, None);
    }

    #[test]
    fn each_prefix_routes_to_its_provider() {
        let prefixes = PrefixMap::default_walker();
        for (prefix, provider) in DEFAULT_PREFIXES {
            let q = Query::parse(&format!("{prefix}hello"), &prefixes);
            assert_eq!(q.target.as_deref(), Some(provider));
            assert_eq!(q.text, "hello");
        }
    }

    #[test]
    fn prefix_with_empty_rest() {
        let q = Query::parse("!", &PrefixMap::default_walker());
        assert_eq!(q.target.as_deref(), Some("command"));
        assert_eq!(q.text, "");
        assert!(q.is_empty());
    }

    #[test]
    fn empty_query_has_no_prefix() {
        let q = Query::parse("", &PrefixMap::default_walker());
        assert_eq!(q.target, None);
        assert!(q.is_empty());
    }

    #[test]
    fn custom_prefix_map() {
        let mut prefixes = PrefixMap::default();
        prefixes.insert('#', "apps");
        let q = Query::parse("#term", &prefixes);
        assert_eq!(q.target.as_deref(), Some("apps"));
        assert_eq!(q.text, "term");
    }
}
