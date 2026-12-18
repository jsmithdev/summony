use super::*;
use crate::provider::Provider;
use crate::testutil::BlockOnExt;

#[test]
fn slash_only_lists_files() {
    let dir = tempfile::tempdir().unwrap();
    make_tree(dir.path());
    let provider = FilesProvider::new_with_search_tool(
        &[dir.path().to_path_buf()],
        10,
        &[],
        Some(empty_search_tool(dir.path())),
    );
    let items = provider
        .search(&query("/"), CancellationToken::new())
        .block_on();
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|item| matches!(item.action, Action::OpenFile(_)))
    );
    assert_eq!(provider.len(), 4);
}

#[test]
fn empty_external_search_falls_back_to_local_index() {
    let dir = tempfile::tempdir().unwrap();
    make_tree(dir.path());
    let tool = empty_search_tool(dir.path());
    let provider =
        FilesProvider::new_with_search_tool(&[dir.path().to_path_buf()], 10, &[], Some(tool));

    let items = provider
        .search(&query("/alpha"), CancellationToken::new())
        .block_on();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "alpha.txt");
    assert_eq!(provider.len(), 4);
}

#[test]
fn index_respects_depth_hidden_and_ignore() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    make_tree(root);
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("target").join("ignored.txt"), "x").unwrap();

    let provider = provider(root, 2, &["target"]);
    let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
    let names: Vec<&str> = index.values().map(String::as_str).collect();
    assert!(names.contains(&"alpha.txt"));
    assert!(names.contains(&"beta.txt"));
    assert!(!names.contains(&"gamma.txt"), "depth 3 exceeds max_depth 2");
    assert!(!names.contains(&".hidden"));
    assert!(!names.contains(&"ignored.txt"));
}
