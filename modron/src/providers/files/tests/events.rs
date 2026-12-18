use super::*;

#[test]
fn apply_event_adds_and_removes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let provider = provider(root, 10, &[]);

    let new_file = root.join("new.txt");
    fs::write(&new_file, "x").unwrap();
    provider.apply_events(&[event(
        notify::EventKind::Create(notify::event::CreateKind::File),
        &new_file,
    )]);
    {
        let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
        assert!(index.contains_key(&new_file));
    }

    fs::remove_file(&new_file).unwrap();
    provider.apply_events(&[event(
        notify::EventKind::Remove(notify::event::RemoveKind::File),
        &new_file,
    )]);
    let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
    assert!(!index.contains_key(&new_file));
}

#[test]
fn apply_event_drops_subtree_of_removed_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("sub").join("a.txt"), "x").unwrap();
    let provider = provider(root, 10, &[]);
    assert_eq!(provider.len(), 1);

    fs::remove_dir_all(root.join("sub")).unwrap();
    provider.apply_events(&[event(
        notify::EventKind::Remove(notify::event::RemoveKind::Folder),
        &root.join("sub"),
    )]);
    assert_eq!(provider.len(), 0);
}

#[test]
fn apply_event_renames_via_modify() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = root.join("old.txt");
    let new = root.join("new.txt");
    fs::write(&old, "x").unwrap();
    let provider = provider(root, 10, &[]);
    assert_eq!(provider.len(), 1);

    fs::rename(&old, &new).unwrap();
    // inotify delivers renames as Modify(Name) for old and new paths.
    provider.apply_events(&[
        event(
            notify::EventKind::Modify(notify::event::ModifyKind::Name(
                notify::event::RenameMode::From,
            )),
            &old,
        ),
        event(
            notify::EventKind::Modify(notify::event::ModifyKind::Name(
                notify::event::RenameMode::To,
            )),
            &new,
        ),
    ]);
    let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
    assert!(!index.contains_key(&old));
    assert!(index.contains_key(&new));
}
