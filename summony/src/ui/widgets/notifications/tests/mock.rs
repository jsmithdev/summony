//! End-to-end tests against mock notification daemons on a private bus
//! (D11b, D14). Skipped unless `SUMMONY_MOCK_DBUS` is set (and, for the
//! mako test, `SUMMONY_MOCK_MAKO` too) — run via `just test-notifications`,
//! which starts `dbus-run-session` + `tests/mock_notifications.py` in both
//! modes.

use std::collections::{HashMap, HashSet};

use crate::ui::widgets::notifications::actions::{clear_history, dismiss_all, mako_dismiss};
use crate::ui::widgets::notifications::dbus::FdnProxy;
use crate::ui::widgets::notifications::read::read_state;
use crate::ui::widgets::notifications::state::{Backend, Urgency, entry_urls};

#[tokio::test]
async fn mock_dunst_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none()
        || std::env::var_os("SUMMONY_MOCK_MAKO").is_some()
    {
        eprintln!("skipping mock_dunst_end_to_end: run `just test-notifications`");
        return;
    }
    let conn = zbus::Connection::session().await.expect("session bus");

    // 1. The mock is detected as dunst; history is newest first.
    let backend = read_state(&conn).await.expect("read_state");
    let Backend::Dunst { displayed, entries } = &backend else {
        panic!("expected dunst backend, got {backend:?}");
    };
    assert_eq!(*displayed, 2);
    let summaries: Vec<&str> = entries.iter().map(|e| e.summary.as_str()).collect();
    assert_eq!(
        summaries,
        vec!["History Two", "History One", "History Zero"]
    );
    assert_eq!(entries[0].app, "Mock App");
    assert!(entries[0].time_us.is_some());

    // 2. A new notification via the standard interface bumps the count.
    let fdn = FdnProxy::builder(&conn)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .expect("fdn proxy");
    fdn.notify(
        "New Displayed".to_string(),
        0,
        "Mock App".to_string(),
        String::new(),
        "body".to_string(),
        Vec::new(),
        HashMap::new(),
        -1,
    )
    .await
    .expect("notify");
    let backend = read_state(&conn).await.expect("read_state 2");
    assert_eq!(backend.displayed(), 3);

    // 3. Dismiss all moves the displayed notifications to the history.
    let backend = read_state(&conn).await.expect("read_state 3");
    dismiss_all(&conn, &backend).await.expect("dismiss_all");
    let backend = read_state(&conn).await.expect("read_state 4");
    assert_eq!(backend.displayed(), 0);
    assert_eq!(backend.entries().len(), 6);
    assert_eq!(backend.entries()[0].summary, "New Displayed");

    // 4. Clear history empties it.
    let backend = read_state(&conn).await.expect("read_state 5");
    clear_history(&conn, &backend).await.expect("clear_history");
    let backend = read_state(&conn).await.expect("read_state 6");
    assert!(backend.entries().is_empty());
}

#[tokio::test]
async fn mock_mako_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none()
        || std::env::var_os("SUMMONY_MOCK_MAKO").is_none()
    {
        eprintln!("skipping mock_mako_end_to_end: run `just test-notifications`");
        return;
    }
    let conn = zbus::Connection::session().await.expect("session bus");

    // 1. The mock exports fr.emersion.Mako and no cmd0, so the dunst probe
    //    fails and detection falls through to mako; history is newest
    //    first and entries carry no timestamps (D14: flat day group).
    let backend = read_state(&conn).await.expect("read_state");
    let Backend::Mako { displayed, entries } = &backend else {
        panic!("expected mako backend, got {backend:?}");
    };
    // D16: displayed entries are parsed in full (mako lists them), so
    // they carry the fields the row actions and mute filtering need.
    let displayed_summaries: Vec<&str> = displayed.iter().map(|e| e.summary.as_str()).collect();
    assert_eq!(displayed_summaries, vec!["Display One", "Display Two"]);
    assert_eq!(displayed[0].app, "Mock App");
    assert_eq!(displayed[0].body, "see https://example.com/d16");
    assert_eq!(displayed[0].urgency, Urgency::Normal);
    assert_eq!(displayed[1].urgency, Urgency::Low);
    // D16: URL detection finds the link on a displayed entry.
    assert_eq!(entry_urls(&displayed[0]), vec!["https://example.com/d16"]);
    let summaries: Vec<&str> = entries.iter().map(|e| e.summary.as_str()).collect();
    assert_eq!(
        summaries,
        vec!["History One", "History Two", "History Three"]
    );
    assert!(entries.iter().all(|e| e.time_us.is_none()));
    assert!(entries.iter().all(|e| e.id.is_some()));
    assert_eq!(entries[0].app, "Mock App");
    assert_eq!(entries[0].body, "first body");

    // 2. Mako's urgency byte decodes (D14): 0 low, 1 normal, 2 critical.
    let urgencies: Vec<Urgency> = entries.iter().map(|e| e.urgency).collect();
    assert_eq!(
        urgencies,
        vec![Urgency::Normal, Urgency::Critical, Urgency::Low]
    );

    // 3. Badge filtering (D16): the bell badge excludes muted apps; mako
    //    lists its displayed notifications, so muting takes effect.
    assert_eq!(backend.badged_displayed(&HashSet::new()), 2);
    let muted: HashSet<String> = ["Mock App".to_string()].into_iter().collect();
    assert_eq!(backend.badged_displayed(&muted), 0);

    // 4. Per-entry dismiss (D15): `DismissNotifications` with the entry's
    //    id removes it from the daemon (the mock also honors history
    //    dismissals — see its note — so this verifies the remote path;
    //    the local hide is the store's job, covered by unit tests).
    let backend = read_state(&conn).await.expect("read_state 4");
    let target = backend
        .entries()
        .iter()
        .find(|e| e.summary == "History One")
        .expect("History One in history");
    mako_dismiss(&conn, target).await.expect("mako_dismiss");
    let backend = read_state(&conn).await.expect("read_state 5");
    let summaries: Vec<&str> = backend
        .entries()
        .iter()
        .map(|e| e.summary.as_str())
        .collect();
    assert_eq!(summaries, vec!["History Two", "History Three"]);
    // The displayed count is untouched: the dismissed entry was history.
    assert_eq!(backend.displayed(), 2);
}
