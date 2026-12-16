//! Shared nucleo fuzzy-matching helper (C2).

use nucleo::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo::{Matcher, Utf32Str};

/// Fuzzy-score `text` against `query` (higher = better, `None` = no match).
///
/// Each word of the query is matched independently (fzf-style), so
/// `repo summony` matches a path containing both words. An empty query
/// never matches — providers handle the empty-query view themselves.
pub fn score(matcher: &mut Matcher, query: &str, text: &str, buf: &mut Vec<char>) -> Option<u32> {
    if query.is_empty() {
        return None;
    }
    let pattern = Pattern::new(
        query,
        CaseMatching::Smart,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    if pattern.atoms.is_empty() {
        return None;
    }
    pattern.score(Utf32Str::new(text, buf), matcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, text: &str) -> Option<u32> {
        let mut matcher = Matcher::default();
        let mut buf = Vec::new();
        super::score(&mut matcher, query, text, &mut buf)
    }

    #[test]
    fn exact_beats_fuzzy() {
        let exact = score("fox", "Fox").expect("exact match");
        // Scattered letters (gaps) score below a contiguous match.
        let fuzzy = score("fox", "Firefox").expect("fuzzy match");
        assert!(exact > fuzzy, "exact {exact} should beat fuzzy {fuzzy}");
    }

    #[test]
    fn no_match_is_none() {
        assert_eq!(score("zzzz", "Firefox"), None);
    }

    #[test]
    fn empty_query_never_matches() {
        assert_eq!(score("", "Firefox"), None);
    }

    #[test]
    fn multiword_matches_all_words() {
        assert!(score("repo summony", "/home/u/repo/summony/Cargo.toml").is_some());
        assert!(score("summony repo", "/home/u/repo/summony/Cargo.toml").is_some());
        assert!(score("repo missing", "/home/u/repo/summony/Cargo.toml").is_none());
    }

    #[test]
    fn smart_case() {
        // fzf-style smart case: lowercase queries match case-insensitively.
        assert!(score("firefox", "FIREFOX").is_some());
        // Queries containing uppercase are case-sensitive.
        assert!(score("FIREFOX", "FIREFOX").is_some());
        assert!(score("FIREFOX", "firefox").is_none());
    }

    #[test]
    fn steam_matches_title_and_description() {
        assert!(score("steam", "Steam").is_some());
        assert!(
            score(
                "steam",
                "Application for managing and playing games on Steam",
            )
            .is_some()
        );
        assert_eq!(score("steam", "Network FileTransfer Game"), None);
    }
}
