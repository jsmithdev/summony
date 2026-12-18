//! End-to-end test against a mock dunst on a private bus (D11b).
//! Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
//! `just test-notifications`, which starts `dbus-run-session` +
//! `tests/mock_notifications.py`.

use std::collections::HashMap;

use zbus::wire::ObjectPath;

use crate::ui::widgets::notifications::actions::{clear_history, dismiss_all};
use crate::ui::widgets::notifications::dbus::FdnProxy;
use crate::ui::widgets::notifications::read::read_state;
use crate::ui::widgets::notifications::state::Backend;

#[tokio::test]
async fn mock_dunst_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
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
    let app = ObjectPath::try_from("/com/example/App").expect("object path");
    fdn.notify(
        "New Displayed".to_string(),
        0,
        app,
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
