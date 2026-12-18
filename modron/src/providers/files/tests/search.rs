use super::*;
use crate::provider::Provider;
use crate::testutil::BlockOnExt;

#[test]
fn search_finds_by_name_and_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    make_tree(root);
    let provider = provider(root, 10, &[]);
    let cancel = CancellationToken::new();

    let by_name = provider.search(&query("/beta"), cancel.clone()).block_on();
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name[0].title, "beta.txt");
    let expected = root.join("sub").join("beta.txt");
    assert!(matches!(
        &by_name[0].action,
        Action::OpenFile(p) if p.as_path() == expected.as_path()
    ));
    assert_eq!(by_name[0].id, expected.to_string_lossy().into_owned());
    assert_eq!(
        by_name[0].subtitle.as_deref(),
        Some(root.join("sub").to_string_lossy().as_ref())
    );

    let by_path = provider
        .search(&query("/sub deep"), cancel.clone())
        .block_on();
    assert_eq!(by_path.len(), 1);
    assert_eq!(by_path[0].title, "gamma.txt");

    assert!(
        provider
            .search(&query("/zzzz"), cancel.clone())
            .block_on()
            .is_empty()
    );
    assert!(provider.search(&query(""), cancel).block_on().is_empty());
}

#[test]
fn unprefixed_queries_do_not_list_files() {
    let dir = tempfile::tempdir().unwrap();
    make_tree(dir.path());
    let provider = provider(dir.path(), 10, &[]);
    let cancel = CancellationToken::new();

    // Bare text is app search; the files provider stays silent.
    assert!(
        provider
            .search(&query("alpha"), cancel.clone())
            .block_on()
            .is_empty()
    );
    // A bare `/` (empty text, routed to files) still lists files.
    assert!(!provider.search(&query("/"), cancel).block_on().is_empty());
}
