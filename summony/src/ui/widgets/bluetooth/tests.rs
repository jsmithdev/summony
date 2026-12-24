use std::collections::HashSet;

use zbus::wire::OwnedObjectPath;

use super::adapter::{
    DeviceInfo, DeviceOp, read_state, remove_device, set_powered, set_trusted, toggle_device,
    toggle_scan,
};
use super::rows::sort_devices;

fn path(s: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(s).unwrap()
}

#[test]
fn device_sorting() {
    let mut devices = vec![
        DeviceInfo {
            path: path("/a"),
            name: "Alpha".into(),
            icon: "bluetooth-symbolic".into(),
            paired: true,
            connected: false,
            trusted: false,
        },
        DeviceInfo {
            path: path("/b"),
            name: "Beta".into(),
            icon: "bluetooth-symbolic".into(),
            paired: false,
            connected: true,
            trusted: false,
        },
        DeviceInfo {
            path: path("/c"),
            name: "Gamma".into(),
            icon: "bluetooth-symbolic".into(),
            paired: true,
            connected: false,
            trusted: false,
        },
        DeviceInfo {
            path: path("/d"),
            name: "Delta".into(),
            icon: "bluetooth-symbolic".into(),
            paired: false,
            connected: false,
            trusted: false,
        },
    ];
    sort_devices(&mut devices, &HashSet::new());
    let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Gamma", "Beta", "Delta"]);
}

/// End-to-end against a mock BlueZ on a private bus (D9).
/// Skipped unless `SUMMONY_MOCK_DBUS` is set — run via
/// `just test-bluetooth`, which starts `dbus-run-session` +
/// `tests/mock_bluetooth.py`.
#[tokio::test]
async fn mock_bluetooth_end_to_end() {
    if std::env::var_os("SUMMONY_MOCK_DBUS").is_none() {
        eprintln!("skipping mock_bluetooth_end_to_end: run `just test-bluetooth`");
        return;
    }
    let conn = zbus::Connection::session().await.expect("session bus");

    // 1. State: powered, paired devices, connected first.
    let state = read_state(&conn).await.expect("read_state");
    assert!(state.powered);
    assert!(!state.discovering);
    let names: Vec<&str> = state.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, vec!["Headset", "Keyboard"]);
    assert!(state.devices[0].connected);
    assert!(state.devices[0].paired);
    assert!(state.devices[1].paired);
    assert!(!state.devices[1].connected);

    // 2. Power toggle round-trips; devices hidden when off.
    set_powered(&conn, false).await.expect("power off");
    let off = read_state(&conn).await.expect("read_state off");
    assert!(!off.powered);
    assert!(off.devices.is_empty());
    set_powered(&conn, true).await.expect("power on");
    assert!(read_state(&conn).await.unwrap().powered);

    // 3. Discovery exposes unpaired devices and belongs to each client.
    assert!(toggle_scan(&conn, false).await.expect("start scan"));
    let state = read_state(&conn).await.unwrap();
    assert!(state.discovering);
    let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
    assert!(!mouse.paired);
    let other_conn = zbus::Connection::session()
        .await
        .expect("second session bus");
    assert!(toggle_scan(&other_conn, false).await.expect("second scan"));
    assert!(!toggle_scan(&conn, true).await.expect("stop scan"));
    assert!(read_state(&conn).await.unwrap().discovering);
    assert!(
        !toggle_scan(&other_conn, true)
            .await
            .expect("stop second scan")
    );
    assert!(!read_state(&conn).await.unwrap().discovering);
    assert!(
        !read_state(&conn)
            .await
            .unwrap()
            .devices
            .iter()
            .any(|d| d.name == "Mouse")
    );

    // 4. Device connect/disconnect round-trips.
    let kb = read_state(&conn)
        .await
        .unwrap()
        .devices
        .into_iter()
        .find(|d| d.name == "Keyboard")
        .expect("keyboard");
    assert_eq!(
        toggle_device(&conn, &kb.path)
            .await
            .expect("connect keyboard"),
        DeviceOp::Connect
    );
    let state = read_state(&conn).await.expect("read_state after connect");
    assert!(
        state
            .devices
            .iter()
            .find(|d| d.path == kb.path)
            .unwrap()
            .connected
    );
    assert_eq!(
        toggle_device(&conn, &kb.path)
            .await
            .expect("disconnect keyboard"),
        DeviceOp::Disconnect
    );
    let state = read_state(&conn)
        .await
        .expect("read_state after disconnect");
    assert!(
        !state
            .devices
            .iter()
            .find(|d| d.path == kb.path)
            .unwrap()
            .connected
    );

    assert!(toggle_scan(&conn, false).await.expect("restart scan"));
    let state = read_state(&conn).await.unwrap();
    let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
    assert_eq!(
        toggle_device(&conn, &mouse.path).await.expect("pair mouse"),
        DeviceOp::Pair
    );
    assert!(!toggle_scan(&conn, true).await.expect("stop scan"));
    let state = read_state(&conn).await.unwrap();
    let mouse = state.devices.iter().find(|d| d.name == "Mouse").unwrap();
    assert!(mouse.paired);
    assert!(!mouse.connected);

    set_trusted(&conn, &mouse.path, true)
        .await
        .expect("trust mouse");
    let trusted = read_state(&conn)
        .await
        .unwrap()
        .devices
        .into_iter()
        .find(|d| d.path == mouse.path)
        .unwrap()
        .trusted;
    assert!(trusted);
    set_trusted(&conn, &mouse.path, false)
        .await
        .expect("untrust mouse");
    remove_device(&conn, &mouse.path)
        .await
        .expect("forget mouse");
    assert!(
        !read_state(&conn)
            .await
            .unwrap()
            .devices
            .iter()
            .any(|d| d.path == mouse.path)
    );
}
