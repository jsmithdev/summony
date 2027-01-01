//! Unit tests for the notifications widget's pure helpers (D11b).

mod mock;

use std::collections::HashMap;

use zbus::wire::{OwnedVariant, Variant};

use std::collections::HashSet;

use super::Snapshot;
use super::muted;
use super::state::{
    Backend, Entry, Urgency, collect_urls, day_label, dict_i64, dict_str, entry_urls, format_us,
    group_by_day, matches_filter, relative_us, status_text, urgency_from_byte,
    urgency_from_dunst_str,
};

fn variant<T: Into<Variant<'static>>>(v: T) -> OwnedVariant {
    OwnedVariant::try_from(v.into()).unwrap()
}

fn entry(summary: &str, body: &str, app: &str, time_us: Option<i64>) -> Entry {
    Entry {
        summary: summary.into(),
        body: body.into(),
        app: app.into(),
        icon: String::new(),
        id: None,
        time_us,
        urgency: Default::default(),
    }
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
    // D16: mako's displayed count is the parsed displayed list's length.
    let mako = Backend::Mako {
        displayed: vec![entry("a", "", "b", None)],
        entries: vec![],
    };
    assert!(!mako.is_dunst());
    assert_eq!(mako.displayed(), 1);
    assert_eq!(Backend::None.displayed(), 0);
    assert!(Backend::None.entries().is_empty());
}

#[test]
fn collect_urls_detects_http_and_https() {
    assert_eq!(
        collect_urls("Visit https://example.com now"),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("see http://example.org/a?b=1#c"),
        vec!["http://example.org/a?b=1#c"]
    );
}

#[test]
fn collect_urls_is_case_insensitive_and_preserves_case() {
    assert_eq!(
        collect_urls("see HTTP://Example.COM/X"),
        vec!["HTTP://Example.COM/X"]
    );
}

#[test]
fn collect_urls_requires_token_start() {
    // Glued to a preceding alphanumeric: not a URL.
    assert!(collect_urls("xhttps://example.com").is_empty());
    assert!(collect_urls("seehttps://example.com").is_empty());
    // Start of string and after punctuation/space are fine.
    assert_eq!(
        collect_urls("https://example.com"),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("(https://example.com)"),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("a https://a.com b https://b.com"),
        vec!["https://a.com", "https://b.com"]
    );
}

#[test]
fn collect_urls_handles_multibyte_text() {
    // Multibyte runes (e.g. `·`) must not panic the byte scanner: the
    // scan steps one byte at a time and can land mid-rune.
    assert_eq!(
        collect_urls("mako · 2 displayed — see https://example.com · done"),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("日本語のテスト https://example.com/テスト"),
        vec!["https://example.com/テスト"]
    );
}

#[test]
fn collect_urls_trims_trailing_punctuation_and_dedups() {
    assert_eq!(
        collect_urls("go to https://example.com."),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("https://example.com,;)"),
        vec!["https://example.com"]
    );
    assert_eq!(
        collect_urls("https://x.com and https://x.com"),
        vec!["https://x.com"]
    );
}

#[test]
fn collect_urls_rejects_bare_schemes() {
    assert!(collect_urls("https://").is_empty());
    assert!(collect_urls("https:// .").is_empty());
    assert!(collect_urls("no urls here").is_empty());
}

#[test]
fn entry_urls_prefers_summary_then_body() {
    // Body only.
    let e = entry(
        "Build failed",
        "see https://ci.example.com/log",
        "app",
        None,
    );
    assert_eq!(entry_urls(&e), vec!["https://ci.example.com/log"]);
    // Summary wins when both carry one.
    let both = entry("https://a.com", "https://b.com", "app", None);
    assert_eq!(entry_urls(&both), vec!["https://a.com"]);
    let neither = entry("plain", "plain body", "app", None);
    assert!(entry_urls(&neither).is_empty());
}

#[test]
fn badged_displayed_filters_muted_apps_on_mako_only() {
    let displayed = vec![
        entry("a", "", "Alpha", None),
        entry("b", "", "Beta", None),
        entry("c", "", "Alpha", None),
    ];
    let mako = Backend::Mako {
        displayed,
        entries: vec![],
    };
    let no_mutes: HashSet<String> = HashSet::new();
    assert_eq!(mako.badged_displayed(&no_mutes), 3);
    let mut mutes = HashSet::new();
    mutes.insert("Alpha".to_string());
    assert_eq!(mako.badged_displayed(&mutes), 1, "only Beta remains");
    // Dunst's count is not attributable per app (D16): muting cannot
    // suppress it.
    let dunst = Backend::Dunst {
        displayed: 5,
        entries: vec![],
    };
    assert_eq!(dunst.badged_displayed(&mutes), 5);
    assert_eq!(Backend::None.badged_displayed(&mutes), 0);
}

#[test]
fn muted_toggle_roundtrips() {
    // Unique app name: the mute set is process-wide and tests run in
    // parallel threads.
    let app = "D16 muted test app";
    assert!(!muted::is_muted(app));
    assert!(muted::toggle(app), "first toggle mutes");
    assert!(muted::is_muted(app));
    assert!(muted::all().contains(app));
    assert!(!muted::toggle(app), "second toggle unmutes");
    assert!(!muted::is_muted(app));
    assert!(!muted::all().contains(app));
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
        entries: vec![entry("a", "", "b", None)],
    };
    // D15: the history count comes from the store snapshot, not the
    // live daemon read.
    snap.history = vec![entry("a", "", "b", None)];
    assert_eq!(status_text(&snap), "dunst · 2 displayed · 1 in history");
    snap.status = "Dismiss all failed: x".into();
    assert_eq!(status_text(&snap), "Dismiss all failed: x");
}

#[test]
fn fingerprint_stable_and_distinguishing() {
    let a = entry("s", "b", "app", Some(1));
    let b = entry("s", "b", "app", Some(1));
    assert_eq!(
        a.fingerprint(),
        b.fingerprint(),
        "same fields, same fingerprint"
    );
    // Every identifying field distinguishes (D15: dedup + dismiss addressing).
    let mut c = a.clone();
    c.summary = "s2".into();
    assert_ne!(a.fingerprint(), c.fingerprint());
    let mut d = a.clone();
    d.body = "b2".into();
    assert_ne!(a.fingerprint(), d.fingerprint());
    let mut e = a.clone();
    e.app = "app2".into();
    assert_ne!(a.fingerprint(), e.fingerprint());
    let mut f = a.clone();
    f.id = Some(7);
    assert_ne!(a.fingerprint(), f.fingerprint());
    let mut g = a.clone();
    g.time_us = Some(2);
    assert_ne!(a.fingerprint(), g.fingerprint());
    // Urgency is not part of the identity: an urgency change is the same
    // notification.
    let mut h = a.clone();
    h.urgency = Urgency::Critical;
    assert_eq!(a.fingerprint(), h.fingerprint());
}

#[test]
fn urgency_parsers() {
    assert_eq!(urgency_from_dunst_str("LOW"), Urgency::Low);
    assert_eq!(urgency_from_dunst_str("CRITICAL"), Urgency::Critical);
    assert_eq!(urgency_from_dunst_str("NORMAL"), Urgency::Normal);
    assert_eq!(urgency_from_dunst_str("UNDEF"), Urgency::Normal);
    assert_eq!(urgency_from_byte(0), Urgency::Low);
    assert_eq!(urgency_from_byte(1), Urgency::Normal);
    assert_eq!(urgency_from_byte(2), Urgency::Critical);
    assert_eq!(urgency_from_byte(9), Urgency::Normal);
}

#[test]
fn matches_filter_is_case_insensitive_on_summary_body_app() {
    let e = entry("Hello World", "the body", "MyApp", None);
    assert!(matches_filter(&e, ""));
    assert!(matches_filter(&e, "hello"));
    assert!(matches_filter(&e, "BODY"));
    assert!(matches_filter(&e, "myapp"));
    assert!(!matches_filter(&e, "nope"));
}

#[test]
fn relative_us_buckets() {
    let now = 1_000_000_000_000_000i64;
    assert_eq!(relative_us(now, now), "just now");
    assert_eq!(relative_us(now, now - 59_000_000), "just now");
    assert_eq!(relative_us(now, now - 60_000_000), "1m ago");
    assert_eq!(relative_us(now, now - 3_600_000_000), "1h ago");
    assert_eq!(relative_us(now, now - 86_400_000_000), "1d ago");
}

#[test]
fn day_label_and_grouping() {
    let now_us = glib::DateTime::now_local().unwrap().to_unix() * 1_000_000;
    assert_eq!(day_label(now_us, now_us).as_deref(), Some("Today"));

    let with_ts = entry("a", "", "app", Some(now_us));
    let groups = group_by_day(std::slice::from_ref(&with_ts), now_us);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label.as_deref(), Some("Today"));
    assert_eq!(groups[0].items, vec![0]);

    // No timestamps at all → a single unlabelled group (mako).
    let flat = vec![entry("a", "", "app", None), entry("b", "", "app", None)];
    let groups = group_by_day(&flat, now_us);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label, None);
    assert_eq!(groups[0].items, vec![0, 1]);

    // Mixed → the timestampless entry falls into a trailing "Earlier".
    let mixed = vec![with_ts, entry("b", "", "app", None)];
    let groups = group_by_day(&mixed, now_us);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].label.as_deref(), Some("Today"));
    assert_eq!(groups[1].label.as_deref(), Some("Earlier"));
    assert_eq!(groups[1].items, vec![1]);

    assert!(group_by_day(&[], now_us).is_empty());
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
