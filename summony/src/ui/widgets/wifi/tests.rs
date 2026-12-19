//! Unit tests for the Wi-Fi widget's pure helpers (D8).

use std::collections::HashMap;

use super::connect::{connection_spec, new_uuid};
use super::dbus::nm_error;
use super::rows::rows_changed;
use super::state::{NetworkInfo, is_locked, ssid_to_string};

#[test]
fn ssid_decoding() {
    assert_eq!(ssid_to_string(b"Hello\0"), "Hello");
    assert_eq!(ssid_to_string(b"Hello"), "Hello");
    assert_eq!(ssid_to_string(b"caf\xc3\xa9\0"), "café");
    assert_eq!(ssid_to_string(b""), "");
}

#[test]
fn locked_detection() {
    assert!(!is_locked(0));
    assert!(is_locked(0x1)); // PRIVACY_WEP
    assert!(is_locked(0x2)); // PRIVACY_WPA
    assert!(is_locked(0x4)); // PRIVACY_RSN
    assert!(is_locked(0x7));
    assert!(!is_locked(0x8)); // AUTH only
}

#[test]
fn uuid_shape() {
    let a = new_uuid();
    let b = new_uuid();
    assert_eq!(a.len(), 36);
    assert_ne!(a, b);
    let bytes = a.as_bytes();
    assert_eq!(bytes[8], b'-');
    assert_eq!(bytes[13], b'-');
    assert_eq!(bytes[18], b'-');
    assert_eq!(bytes[23], b'-');
    assert_eq!(bytes[14], b'4'); // version
    assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b')); // variant
}

#[test]
fn connection_spec_open() {
    let spec = connection_spec(b"OpenNet", None);
    assert_eq!(spec.len(), 3);
    let connection: HashMap<String, String> = spec["connection"].clone().try_into().unwrap();
    assert_eq!(connection["id"], "OpenNet");
    assert_eq!(connection["type"], "802-11-wireless");
    assert_eq!(connection["uuid"].len(), 36);
    let wifi: HashMap<String, Vec<u8>> = spec["wifi"].clone().try_into().unwrap();
    assert_eq!(wifi["ssid"], b"OpenNet");
    let security: HashMap<String, String> = spec["wifi-security"].clone().try_into().unwrap();
    assert_eq!(security["key-mgmt"], "none");
    assert!(!security.contains_key("psk"));
}

#[test]
fn connection_spec_psk() {
    let spec = connection_spec(b"net-5G", Some("s3cret"));
    let security: HashMap<String, String> = spec["wifi-security"].clone().try_into().unwrap();
    assert_eq!(security["key-mgmt"], "wpa-psk");
    assert_eq!(security["psk"], "s3cret");
}

#[test]
fn nm_error_maps_missing_name() {
    let missing = zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown(
        "The name is not activatable".into(),
    )));
    assert_eq!(nm_error(missing), "NetworkManager is not running");
    let no_owner = zbus::Error::FDO(Box::new(zbus::fdo::Error::NameHasNoOwner(
        "no owner".into(),
    )));
    assert_eq!(nm_error(no_owner), "NetworkManager is not running");
    let other = zbus::Error::InvalidReply;
    assert_eq!(nm_error(other), "Invalid D-Bus method reply");
}

#[test]
fn rows_changed_detection() {
    let now = vec![NetworkInfo {
        ssid: "A".into(),
        strength: 80,
        locked: true,
    }];
    let same = vec![(
        "A".to_string(),
        81, // within the 10% bucket
        true,
    )];
    assert!(!rows_changed(&same, &now));
    let different_strength = vec![("A".to_string(), 40, true)];
    assert!(rows_changed(&different_strength, &now));
    let different_ssid = vec![("B".to_string(), 80, true)];
    assert!(rows_changed(&different_ssid, &now));
    let different_lock = vec![("A".to_string(), 80, false)];
    assert!(rows_changed(&different_lock, &now));
    assert!(rows_changed(&[], &now));
}
