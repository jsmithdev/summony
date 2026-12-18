//! Turn index entries into result items (C2).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nucleo::Matcher;
use tokio_util::sync::CancellationToken;

use crate::fuzzy;
use crate::item::{Action, Item};
use crate::query::Query;

use super::{ID, MAX_RESULTS};

pub(super) fn items_from_index(
    index: &HashMap<PathBuf, String>,
    query: &Query,
    cancel: CancellationToken,
) -> Vec<Item> {
    if query.is_empty() {
        let mut paths: Vec<_> = index.iter().collect();
        paths.sort_unstable_by_key(|(path, _)| *path);
        return paths
            .into_iter()
            .take(MAX_RESULTS)
            .enumerate()
            .map(|(rank, (path, name))| file_item(path, name, (MAX_RESULTS - rank) as f64))
            .collect();
    }

    let mut matcher = Matcher::default();
    let mut buf = Vec::new();
    let mut scored: Vec<(u32, &PathBuf, &String)> = Vec::new();
    for (i, (path, name)) in index.iter().enumerate() {
        if i % 256 == 0 && cancel.is_cancelled() {
            return Vec::new();
        }
        let full = path.to_string_lossy();
        if let Some(score) = fuzzy::score(&mut matcher, &query.text, &full, &mut buf) {
            scored.push((score, path, name));
        }
    }
    scored.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    scored
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(score, path, name)| file_item(path, name, score as f64))
        .collect()
}

fn file_item(path: &Path, name: &str, score: f64) -> Item {
    let mut item = Item::new(
        path.to_string_lossy().into_owned(),
        name.to_string(),
        Action::OpenFile(path.to_path_buf()),
    );
    item.subtitle = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned());
    item.score = score;
    item.provider = ID.to_string();
    item
}
