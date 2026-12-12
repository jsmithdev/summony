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

/// The clock format (D2): abbreviated weekday, abbreviated month, day,
/// hour:minute (24 h).
pub const FORMAT: &str = "%a, %b %d · %H:%M";

/// Format the current local time (D2).
pub fn format_now() -> String {
    match DateTime::now_local() {
        Ok(dt) => format_at(&dt),
        Err(e) => {
            tracing::warn!("cannot read local time: {e}");
            String::new()
        }
    }
}

/// Format a specific time (D2; split out so tests can pin a timestamp).
pub fn format_at(dt: &DateTime) -> String {
    match dt.format(FORMAT) {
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
    fn formats_fixed_timestamp() {
        // 2026-12-08 is a Tuesday (en_US / C locale).
        assert_eq!(format_at(&at(2026, 12, 8, 14, 5)), "Tue, Dec 08 · 14:05");
    }

    #[test]
    fn format_now_is_well_formed() {
        let s = format_now();
        let time = s.split('·').nth(1).expect("date · time").trim();
        let mut parts = time.split(':');
        let hour: u32 = parts.next().expect("hour").parse().expect("numeric hour");
        let minute: u32 = parts
            .next()
            .expect("minute")
            .parse()
            .expect("numeric minute");
        assert!(parts.next().is_none(), "expected HH:MM, got {time:?}");
        assert!(hour < 24 && minute < 60, "got {hour:02}:{minute:02}");
    }
}
