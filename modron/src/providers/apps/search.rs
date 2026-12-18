//! Search the app index with nucleo (C3).

use nucleo::Matcher;
use tokio_util::sync::CancellationToken;

use crate::fuzzy;
use crate::item::Item;
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

use super::entry::AppEntry;
use super::items::to_item;
use super::{AppsProvider, ID};

/// Bonus for a name match over a metadata mention.
const NAME_MATCH_BONUS: f64 = 1_000.0;

impl Provider for AppsProvider {
    fn id(&self) -> &str {
        ID
    }

    fn speed(&self) -> Speed {
        Speed::Fast
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            let index = self.index.read().unwrap_or_else(|p| p.into_inner()).clone();
            if query.is_empty() {
                // Default view (D4): apps by usage, then alphabetical.
                let mut items: Vec<Item> = index.iter().map(to_item).collect();
                items.sort_by(|a, b| {
                    let boost_a = self.usage.boost(&a.id);
                    let boost_b = self.usage.boost(&b.id);
                    boost_b
                        .total_cmp(&boost_a)
                        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                });
                return items;
            }

            let mut matcher = Matcher::default();
            let mut buf = Vec::new();
            let mut scored: Vec<(f64, &AppEntry)> = Vec::new();
            for (i, entry) in index.iter().enumerate() {
                if i % 128 == 0 && cancel.is_cancelled() {
                    return Vec::new();
                }
                let name = fuzzy::score(&mut matcher, &query.text, &entry.name, &mut buf);
                let other = entry
                    .generic
                    .as_deref()
                    .and_then(|t| fuzzy::score(&mut matcher, &query.text, t, &mut buf))
                    .or_else(|| {
                        entry
                            .comment
                            .as_deref()
                            .and_then(|t| fuzzy::score(&mut matcher, &query.text, t, &mut buf))
                    })
                    .or_else(|| {
                        fuzzy::score(
                            &mut matcher,
                            &query.text,
                            &entry.keywords.join(" "),
                            &mut buf,
                        )
                    })
                    .or_else(|| {
                        fuzzy::score(
                            &mut matcher,
                            &query.text,
                            &entry.categories.join(" "),
                            &mut buf,
                        )
                    })
                    .or_else(|| fuzzy::score(&mut matcher, &query.text, &entry.id, &mut buf));
                if let Some((score, name_match)) = name
                    .map(|score| (score, true))
                    .or_else(|| other.map(|score| (score, false)))
                {
                    let score = f64::from(score) + if name_match { NAME_MATCH_BONUS } else { 0.0 };
                    scored.push((score, entry));
                }
            }
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            scored
                .into_iter()
                .map(|(score, entry)| {
                    let mut item = to_item(entry);
                    item.score = score;
                    item
                })
                .collect()
        })
    }
}
