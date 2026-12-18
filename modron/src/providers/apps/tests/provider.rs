//! Provider search tests.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::item::Action;
use crate::provider::Provider;
use crate::query::Query;
use crate::testutil::BlockOnExt;
use crate::usage::UsageStats;

use super::actions::SAMPLE_WITH_ACTIONS;
use super::*;

#[test]
fn provider_exposes_actions_as_extra_actions() {
    let (_dir, app_dir) = temp_app_dir(&[("chromium.desktop", SAMPLE_WITH_ACTIONS)]);
    let provider = AppsProvider::with_dirs(
        vec![app_dir],
        Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
    );
    let query = Query::parse("chromium", &crate::query::PrefixMap::default_walker());
    let items = provider.search(&query, CancellationToken::new()).block_on();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].extra_actions.len(), 2);
    assert_eq!(items[0].extra_actions[0].label, "New Window");
    assert_eq!(
        items[0].extra_actions[0].action,
        Action::LaunchAppAction {
            app: "chromium".into(),
            action_id: "new-window".into(),
            command: "chromium".into(),
        }
    );
}

#[test]
fn provider_finds_by_name_keyword_and_category() {
    let (_dir, app_dir) = temp_app_dir(&[("test-editor.desktop", SAMPLE)]);
    let provider = AppsProvider::with_dirs(
        vec![app_dir],
        Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
    );
    assert_eq!(provider.len(), 1);

    let query = |text: &str| Query::parse(text, &crate::query::PrefixMap::default_walker());
    let cancel = CancellationToken::new();

    let by_name = provider
        .search(&query("test edit"), cancel.clone())
        .block_on();
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name[0].title, "Test Editor");
    assert!(matches!(by_name[0].action, Action::LaunchApp(ref id) if id == "test-editor"));
    assert_eq!(by_name[0].icon.as_deref(), Some("test-editor"));

    let by_keyword = provider
        .search(&query("writing"), cancel.clone())
        .block_on();
    assert_eq!(by_keyword.len(), 1);

    let by_category = provider
        .search(&query("texteditor"), cancel.clone())
        .block_on();
    assert_eq!(by_category.len(), 1);

    let miss = provider.search(&query("zzzz"), cancel.clone()).block_on();
    assert!(miss.is_empty());
}

#[test]
fn empty_query_lists_apps() {
    let (_dir, app_dir) = temp_app_dir(&[
        (
            "b.desktop",
            "[Desktop Entry]\nType=Application\nName=Beta\n",
        ),
        (
            "a.desktop",
            "[Desktop Entry]\nType=Application\nName=Alpha\n",
        ),
    ]);
    let provider = AppsProvider::with_dirs(
        vec![app_dir],
        Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
    );
    let query = Query::parse("", &crate::query::PrefixMap::default_walker());
    let items = provider.search(&query, CancellationToken::new()).block_on();
    assert_eq!(
        items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        vec!["Alpha", "Beta"]
    );
}
