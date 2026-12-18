//! Unit tests for the notifications widget's pure helpers (D11b).

mod mock;

use std::collections::HashMap;

use zbus::wire::{OwnedVariant, Variant};

use super::Snapshot;
use super::state::{Backend, Entry, dict_i64, dict_str, format_us, status_text};

fn variant<T: Into<Variant<'static>>>(v: T) -> OwnedVariant {
    OwnedVariant::try_from(v.into()).unwrap()
}

fn dunst_entry(summary: &str, app: &str, time_us: Option<i64>) -> HashMap<String, OwnedVariant> {
    let mut d: HashMap<String, OwnedVariant> = HashMap::new();
    d.insert("summary".into(), variant(summary.to_string()));
    d.insert("appname".into(), variant(app.to_string()));
    if let Some(t) = time_us {
        d.insert("timestamp".into(), variant(t));
    }
    d
}

#[test]
fn dunst_entry_parsing() {
    let d = dunst_entry("Hello", "Mock App", Some(1_700_000_000_000_000));
    assert_eq!(dict_str(&d, "summary"), "Hello");
    assert_eq!(dict_str(&d, "appname"), "Mock App");
    assert_eq!(dict_i64(&d, "timestamp"), Some(1_700_000_000_000_000));
}

#[test]
fn entry_missing_fields_default() {
    let d: HashMap<String, OwnedVariant> = HashMap::new();
    assert_eq!(dict_str(&d, "summary"), "");
    assert_eq!(dict_i64(&d, "timestamp"), None);
}

#[test]
fn backend_helpers() {
    assert!(!Backend::None.supported());
    assert!(!Backend::Unsupported { daemon: "x".into() }.supported());
    let dunst = Backend::Dunst {
        displayed: 3,
        entries: vec![],
    };
    assert!(dunst.supported());
    assert!(dunst.is_dunst());
    assert_eq!(dunst.displayed(), 3);
    assert_eq!(dunst.name(), "dunst");
    let mako = Backend::Mako {
        displayed: 1,
        entries: vec![],
    };
    assert!(!mako.is_dunst());
    assert_eq!(mako.displayed(), 1);
    assert_eq!(Backend::None.displayed(), 0);
    assert!(Backend::None.entries().is_empty());
}

#[test]
fn status_text_variants() {
    let mut snap = Snapshot::default();
    assert_eq!(status_text(&snap), "No notification daemon running");
    snap.backend = Backend::Unsupported {
        daemon: "gnome-shell".into(),
    };
    assert_eq!(
        status_text(&snap),
        "Daemon 'gnome-shell' not supported (v1: dunst, mako)"
    );
    snap.backend = Backend::Dunst {
        displayed: 2,
        entries: vec![Entry {
            summary: "a".into(),
            app: "b".into(),
            time_us: None,
        }],
    };
    assert_eq!(status_text(&snap), "dunst · 2 displayed · 1 in history");
    snap.status = "Dismiss all failed: x".into();
    assert_eq!(status_text(&snap), "Dismiss all failed: x");
}

#[test]
fn format_us_shape() {
    let us = 1_700_000_000_000_000i64;
    let formatted = format_us(Some(us));
    assert_eq!(formatted.len(), 5, "got {formatted:?}");
    assert_eq!(formatted.as_bytes()[2], b':');
    let expected = glib::DateTime::from_unix_local(us.div_euclid(1_000_000))
        .unwrap()
        .format("%H:%M")
        .unwrap()
        .to_string();
    assert_eq!(formatted, expected);
    assert_eq!(format_us(None), "");
}
