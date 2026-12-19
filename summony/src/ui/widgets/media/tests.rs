use std::collections::HashMap;

use zbus::wire::{OwnedVariant, Variant};

use super::mpris::{
    extract_metadata, file_url_to_path, next_track, play_pause, prev_track, read_state,
};

fn variant<T: Into<Variant<'static>>>(v: T) -> OwnedVariant {
    OwnedVariant::try_from(v.into()).unwrap()
}

#[test]
fn file_url_parsing() {
    assert_eq!(
        file_url_to_path("file:///tmp/art.png").as_deref(),
        Some("/tmp/art.png")
    );
    assert_eq!(
        file_url_to_path("file://art.png").as_deref(),
        Some("art.png")
    );
    assert_eq!(
        file_url_to_path("file:///tmp/album%20art.png").as_deref(),
        Some("/tmp/album art.png")
    );
    assert_eq!(file_url_to_path("https://example.com/a.png"), None);
    assert_eq!(file_url_to_path("file://"), None);
    assert_eq!(file_url_to_path(""), None);
}

#[test]
fn metadata_extraction() {
    let mut meta: HashMap<String, OwnedVariant> = HashMap::new();
    meta.insert("xesam:title".into(), variant("Test Song".to_string()));
    meta.insert(
        "xesam:artist".into(),
        variant(vec!["Mock Artist".to_string()]),
    );
    meta.insert(
        "mpris:artUrl".into(),
        variant("file:///tmp/art.png".to_string()),
    );
    let (title, artist, art) = extract_metadata(&meta);
    assert_eq!(title, "Test Song");
    assert_eq!(artist, "Mock Artist");
    assert_eq!(art.as_deref(), Some("/tmp/art.png"));
}

#[test]
fn metadata_missing_fields() {
    let meta: HashMap<String, OwnedVariant> = HashMap::new();
    let (title, artist, art) = extract_metadata(&meta);
    assert!(title.is_empty());
    assert!(artist.is_empty());
    assert!(art.is_none());
}

#[test]
fn metadata_keeps_https_art_url_for_fetching() {
    let mut meta: HashMap<String, OwnedVariant> = HashMap::new();
    let url = "https://i.scdn.co/image/test-art";
    meta.insert("mpris:artUrl".into(), variant(url.to_string()));
    let (_, _, art) = extract_metadata(&meta);
    assert_eq!(art.as_deref(), Some(url));
}

/// End-to-end against mock MPRIS players on a private bus (D10).
/// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
/// `just test-media`, which starts `dbus-run-session` +
/// `tests/mock_mpris.py`.
#[tokio::test]
async fn mock_mpris_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
        eprintln!("skipping mock_mpris_end_to_end: run `just test-media`");
        return;
    }
    let conn = zbus::Connection::session().await.expect("session bus");

    // 1. Two players, sorted by identity, with metadata.
    let players = read_state(&conn).await.expect("read_state");
    let names: Vec<&str> = players.iter().map(|p| p.identity.as_str()).collect();
    assert_eq!(names, vec!["Mock Player One", "Mock Player Two"]);
    assert_eq!(players[0].status, "Playing");
    assert_eq!(players[0].title, "Test Song");
    assert_eq!(players[0].artist, "Mock Artist");
    assert_eq!(players[0].art.as_deref(), Some("/tmp/mock-art.png"));
    assert!(players[0].can_play);
    assert!(players[0].can_go_next);
    assert_eq!(players[1].status, "Paused");
    assert_eq!(players[1].title, "Other Song");
    assert!(players[1].art.is_none());

    // 2. PlayPause toggles the status.
    let bus2 = players[1].bus_name.clone();
    play_pause(&conn, &bus2).await.expect("play_pause");
    let players = read_state(&conn).await.expect("read_state 2");
    assert_eq!(players[1].status, "Playing");

    // 3. Next/Previous walk the mock track list.
    let bus1 = players[0].bus_name.clone();
    next_track(&conn, &bus1).await.expect("next");
    let players = read_state(&conn).await.expect("read_state 3");
    assert_eq!(players[0].title, "Test Song 2");
    prev_track(&conn, &bus1).await.expect("previous");
    let players = read_state(&conn).await.expect("read_state 4");
    assert_eq!(players[0].title, "Test Song");
}
