//! Live clock for the top bar (D2): 1 s tick, locale-aware.
//!
//! Formatting goes through `glib::DateTime::format`, which applies the
//! system locale's `LC_TIME` category (D2: locale-aware). The tick
//! re-reads the wall clock each second (no accumulated counter, so the
//! clock never drifts).

use std::time::Duration;

use glib::DateTime;

/// Tick interval (D2).
pub const TICK: Duration = Duration::from_secs(1);

/// Clock formats (D2): abbreviated weekday, abbreviated month, day,
/// hour:minute — 24 h, or 12 h with the locale's AM/PM marker.
pub const FORMAT_24H: &str = "%a, %b %d · %H:%M";
pub const FORMAT_12H: &str = "%a, %b %d · %I:%M %p";

/// Format the current local time (D2).
pub fn format_now(twelve_hour: bool) -> String {
    match DateTime::now_local() {
        Ok(dt) => format_at(&dt, twelve_hour),
        Err(e) => {
            tracing::warn!("cannot read local time: {e}");
            String::new()
        }
    }
}

/// Format a specific time (D2; split out so tests can pin a timestamp).
pub fn format_at(dt: &DateTime, twelve_hour: bool) -> String {
    match dt.format(if twelve_hour { FORMAT_12H } else { FORMAT_24H }) {
        Ok(s) => s.to_string(),
        Err(e) => {
            tracing::warn!("clock format failed: {e}");
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> DateTime {
        let tz = glib::TimeZone::new(Some("UTC"));
        DateTime::new(&tz, year, month, day, hour, minute, 0.0).expect("valid date")
    }

    #[test]
    fn formats_fixed_timestamp_24h() {
        // 2026-12-08 is a Tuesday (en_US / C locale).
        assert_eq!(
            format_at(&at(2026, 12, 8, 14, 5), false),
            "Tue, Dec 08 · 14:05"
        );
    }

    #[test]
    fn formats_fixed_timestamp_12h() {
        // 2026-12-08 is a Tuesday (en_US / C locale).
        assert_eq!(
            format_at(&at(2026, 12, 8, 14, 5), true),
            "Tue, Dec 08 · 02:05 PM"
        );
        assert_eq!(
            format_at(&at(2026, 12, 8, 9, 5), true),
            "Tue, Dec 08 · 09:05 AM"
        );
    }

    #[test]
    fn format_now_is_well_formed() {
        // Locale-dependent parts (weekday, month, AM/PM) are not asserted;
        // only the `date · time` shape.
        for twelve in [false, true] {
            let s = format_now(twelve);
            assert!(!s.is_empty(), "empty clock for twelve_hour={twelve}");
            assert!(s.contains('·'), "expected `date · time`, got {s:?}");
        }
    }
}
