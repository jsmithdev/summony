//! Ranking tests and a manual probe of the real system index.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::provider::Provider;
use crate::query::Query;
use crate::testutil::BlockOnExt;
use crate::usage::UsageStats;

use super::*;

#[test]
fn title_match_ranks_above_metadata_mentions() {
    let metadata_apps: Vec<_> = (0..12)
        .map(|i| {
            let filename = format!("game-{i}.desktop");
            let contents = format!(
                "[Desktop Entry]\nType=Application\nName=Game {i}\nComment=Available on Steam\n"
            );
            (filename, contents)
        })
        .collect();
    let mut files: Vec<_> = metadata_apps
        .iter()
        .map(|(filename, contents)| (filename.as_str(), contents.as_str()))
        .collect();
    files.push((
        "steam.desktop",
        "[Desktop Entry]\nType=Application\nName=Steam\n",
    ));

    let (_dir, app_dir) = temp_app_dir(&files);
    let provider = AppsProvider::with_dirs(
        vec![app_dir],
        Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
    );
    let query = Query::parse("steam", &crate::query::PrefixMap::default_walker());
    let items = provider.search(&query, CancellationToken::new()).block_on();

    assert_eq!(items[0].title, "Steam");
    assert!(items[0].score > items[1].score);
}

#[test]
#[ignore = "manual: probes the real system index"]
fn probe_real_index_steam() {
    let provider = AppsProvider::new(Arc::new(UsageStats::load(PathBuf::from(
        "/nonexistent/usage.json",
    ))));
    let dirs = app_dirs();
    eprintln!("dirs: {dirs:?}");
    eprintln!("index len: {}", provider.len());
    let query = Query::parse("steam", &crate::query::PrefixMap::default_walker());
    let items = provider.search(&query, CancellationToken::new()).block_on();
    for i in &items {
        eprintln!("{} score={} id={}", i.title, i.score, i.id);
    }
    let query2 = Query::parse("bra", &crate::query::PrefixMap::default_walker());
    let items2 = provider
        .search(&query2, CancellationToken::new())
        .block_on();
    for i in &items2 {
        eprintln!("bra: {} score={} id={}", i.title, i.score, i.id);
    }
}
