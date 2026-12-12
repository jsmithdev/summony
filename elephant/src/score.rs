//! Scoring & ranking (C2, D4): usage boost, per-provider cap, dedupe by
//! id, stable ordering.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::item::Item;
use crate::usage::UsageStats;

/// Maximum items kept per provider (C2).
pub const MAX_PER_PROVIDER: usize = 10;

/// Finalize a provider's items (C2, D4):
/// 1. apply the usage boost (C8) — before the cap, so the cap keeps the
///    most-used items (D4: default view = top apps by usage),
/// 2. cap each provider at [`MAX_PER_PROVIDER`] (items arrive best-first),
/// 3. dedupe by item id (keep the highest score),
/// 4. sort by [`final_order`]: score descending, then title, then id.
pub fn rank(mut items: Vec<Item>, usage: &UsageStats) -> Vec<Item> {
    for item in &mut items {
        item.score += usage.boost(&item.id);
    }

    // Best-first so the per-provider cap keeps the strongest items even if
    // a provider delivers out of order.
    items.sort_by(final_order);
    let mut capped: Vec<Item> = Vec::with_capacity(items.len());
    let mut per_provider: HashMap<String, usize> = HashMap::new();
    for item in items {
        let keep = per_provider.get(&item.provider).copied().unwrap_or(0) < MAX_PER_PROVIDER;
        if keep {
            *per_provider.entry(item.provider.clone()).or_insert(0) += 1;
            capped.push(item);
        }
    }

    let mut best: HashMap<String, Item> = HashMap::with_capacity(capped.len());
    for item in capped {
        match best.get(&item.id) {
            Some(prev) if prev.score >= item.score => {}
            _ => {
                best.insert(item.id.clone(), item);
            }
        }
    }

    let mut out: Vec<Item> = best.into_values().collect();
    out.sort_by(final_order);
    out
}

/// Final display order (D4): score descending, then title (case-
/// insensitive) ascending, then id ascending for a stable, deterministic
/// order.
fn final_order(a: &Item, b: &Item) -> Ordering {
    b.score
        .total_cmp(&a.score)
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Action;

    fn item(id: &str, provider: &str, score: f64) -> Item {
        let mut item = Item::new(id, id, Action::Custom(id.to_string()));
        item.score = score;
        item.provider = provider.to_string();
        item
    }

    fn empty_usage() -> UsageStats {
        UsageStats::load(std::path::PathBuf::from("/nonexistent/usage.json"))
    }

    #[test]
    fn higher_score_ranks_first() {
        let usage = empty_usage();
        let out = rank(vec![item("a", "p1", 40.0), item("b", "p2", 100.0)], &usage);
        assert_eq!(out[0].id, "b");
        assert_eq!(out[1].id, "a");
    }

    #[test]
    fn dedupe_keeps_highest_score() {
        let usage = empty_usage();
        let out = rank(
            vec![item("same", "p1", 30.0), item("same", "p2", 90.0)],
            &usage,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].score, 90.0);
        assert_eq!(out[0].provider, "p2");
    }

    #[test]
    fn per_provider_cap() {
        let usage = empty_usage();
        let items: Vec<Item> = (0..15)
            .map(|i| item(&format!("a{i}"), "p1", i as f64))
            .collect();
        let out = rank(items, &usage);
        assert_eq!(out.len(), MAX_PER_PROVIDER);
        // the best 10 survive
        assert_eq!(out[0].id, "a14");
        assert_eq!(out.last().unwrap().id, "a5");
    }

    #[test]
    fn cap_applies_per_provider() {
        let usage = empty_usage();
        let mut items: Vec<Item> = (0..12)
            .map(|i| item(&format!("a{i}"), "p1", 100.0 + i as f64))
            .collect();
        items.extend((0..12).map(|i| item(&format!("b{i}"), "p2", 50.0 + i as f64)));
        let out = rank(items, &usage);
        assert_eq!(out.len(), 2 * MAX_PER_PROVIDER);
    }

    #[test]
    fn usage_boost_breaks_ties() {
        let dir = tempfile::tempdir().unwrap();
        let usage = UsageStats::load(dir.path().join("usage.json"));
        usage.record("b");
        usage.record("b");
        // Equal base scores; the used item ranks first (C2/C8).
        let out = rank(vec![item("a", "p1", 50.0), item("b", "p2", 50.0)], &usage);
        assert_eq!(out[0].id, "b");
    }

    #[test]
    fn ties_break_on_title_then_id() {
        let usage = empty_usage();
        let out = rank(
            vec![
                item("z", "p1", 50.0),
                item("a", "p2", 50.0),
                item("m", "p3", 50.0),
            ],
            &usage,
        );
        assert_eq!(
            out.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "m", "z"]
        );
    }

    #[test]
    fn title_beats_id_in_tie_break() {
        // The tie break is on the display title, not the id (D4: "then
        // alphabetical" means what the user sees).
        let usage = empty_usage();
        let mut alpha = item("zzz", "p1", 50.0);
        alpha.title = "Alpha".to_string();
        let mut beta = item("aaa", "p2", 50.0);
        beta.title = "Beta".to_string();
        let out = rank(vec![beta, alpha], &usage);
        assert_eq!(out[0].id, "zzz");
        assert_eq!(out[1].id, "aaa");
    }

    #[test]
    fn boost_applies_before_cap() {
        // D4: the default view is "apps by usage, then alpha" — the usage
        // boost must be applied before the per-provider cap, or a heavily
        // used app with a zero base score would be cut by the cap.
        let dir = tempfile::tempdir().unwrap();
        let usage = UsageStats::load(dir.path().join("usage.json"));
        usage.record("fav");
        let mut items: Vec<Item> = (0..12).map(|i| item(&format!("a{i}"), "p1", 0.0)).collect();
        items.push(item("fav", "p1", 0.0));
        let out = rank(items, &usage);
        assert_eq!(out.len(), MAX_PER_PROVIDER);
        assert_eq!(out[0].id, "fav");
    }
}
