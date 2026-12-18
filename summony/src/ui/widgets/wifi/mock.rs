//! End-to-end test against a mock NetworkManager on a private bus (D8).
//! Skipped unless `SUMMONY_MOCK_DBUS` is set — run via `just test-wifi`,
//! which starts `dbus-run-session` + `tests/mock_nm.py`.

use super::connect::{connect_network, set_radio};
use super::read::read_state;

#[tokio::test]
async fn mock_nm_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
        eprintln!("skipping mock_nm_end_to_end: run `just test-wifi`");
        return;
    }
    let conn = zbus::Connection::session().await.expect("session bus");

    // 1. State: three networks, strongest first, correct lock flags.
    let state = read_state(&conn).await.expect("read_state");
    assert!(state.wireless_enabled);
    assert_eq!(state.current.as_deref(), Some("MockNet-5G"));
    let ssids: Vec<&str> = state.networks.iter().map(|n| n.ssid.as_str()).collect();
    assert_eq!(ssids, vec!["MockNet-5G", "CafeOpen", "OldWpa"]);
    assert_eq!(state.networks[0].strength, 92);
    assert!(state.networks[0].locked);
    assert!(!state.networks[1].locked);
    assert!(state.networks[2].locked);

    // 2. Radio toggle round-trips.
    set_radio(&conn, false).await.expect("set_radio off");
    assert!(!read_state(&conn).await.unwrap().wireless_enabled);
    set_radio(&conn, true).await.expect("set_radio on");
    assert!(read_state(&conn).await.unwrap().wireless_enabled);

    // 3. Connecting to the open network activates it.
    connect_network(&conn, b"CafeOpen", None)
        .await
        .expect("connect open");
    let state = read_state(&conn).await.expect("read_state after connect");
    assert_eq!(state.current.as_deref(), Some("CafeOpen"));

    // 4. Connecting to a locked network with a PSK activates it.
    connect_network(&conn, b"OldWpa", Some("hunter2"))
        .await
        .expect("connect psk");
    let state = read_state(&conn)
        .await
        .expect("read_state after psk connect");
    assert_eq!(state.current.as_deref(), Some("OldWpa"));
}
