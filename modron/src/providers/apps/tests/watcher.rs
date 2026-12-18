//! Filesystem-watcher tests.

use std::time::Duration;

use notify::event::{AccessKind, AccessMode, CreateKind, ModifyKind, RemoveKind};
use notify::{Event, EventKind, RecursiveMode, Watcher};

use super::*;

#[test]
fn ignores_read_events_but_tracks_changes() {
    for kind in [
        EventKind::Access(AccessKind::Open(AccessMode::Read)),
        EventKind::Access(AccessKind::Read),
        EventKind::Access(AccessKind::Close(AccessMode::Read)),
    ] {
        assert!(!affects_index(&Event::new(kind)));
    }
    for kind in [
        EventKind::Create(CreateKind::File),
        EventKind::Modify(ModifyKind::Any),
        EventKind::Remove(RemoveKind::File),
    ] {
        assert!(affects_index(&Event::new(kind)));
    }
}

#[test]
fn watcher_ignores_reads_and_reports_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.desktop");
    std::fs::write(&path, "original").unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut watcher = notify::RecommendedWatcher::new(sender, watcher_config()).unwrap();
    watcher
        .watch(dir.path(), RecursiveMode::NonRecursive)
        .unwrap();

    std::fs::read_to_string(&path).unwrap();
    assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());

    std::fs::write(&path, "updated").unwrap();
    let event = receiver
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert!(affects_index(&event));
}
