//! Small platform helpers.

use std::sync::Mutex;
use std::time::Duration;

use tracing::{debug, info};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerformanceSnapshot {
    pub warm_show: Option<Duration>,
    pub idle_rss_kb: Option<u64>,
    pub app_index: Option<(Duration, usize)>,
}

static PERFORMANCE: Mutex<PerformanceSnapshot> = Mutex::new(PerformanceSnapshot {
    warm_show: None,
    idle_rss_kb: None,
    app_index: None,
});

pub fn record_warm_show(elapsed: Duration) {
    if let Ok(mut stats) = PERFORMANCE.lock() {
        stats.warm_show = Some(elapsed);
    }
}

pub fn record_app_index(elapsed: Duration, app_count: usize) {
    if let Ok(mut stats) = PERFORMANCE.lock() {
        stats.app_index = Some((elapsed, app_count));
    }
}

pub fn snapshot() -> PerformanceSnapshot {
    let mut stats = PERFORMANCE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    stats.idle_rss_kb = read_vm_rss_kb();
    stats
}

/// Parse the VmRSS value (kB) from `/proc/self/status` content.
fn parse_vm_rss(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
}

fn read_vm_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_vm_rss(&status)
}

/// Log the current process RSS (B1: idle RSS is logged at startup).
pub fn log_idle_rss() {
    let status = match std::fs::read_to_string("/proc/self/status") {
        Ok(s) => s,
        Err(e) => {
            debug!("cannot read /proc/self/status: {e}");
            return;
        }
    };
    match parse_vm_rss(&status) {
        Some(rss_kb) => info!("idle RSS: {rss_kb} kB"),
        None => debug!("VmRSS not found in /proc/self/status"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_vm_rss;

    #[test]
    fn parses_vm_rss() {
        let status = "Name:\tsummony\nVmPeak:\t  1000 kB\nVmRSS:\t  12345 kB\nThreads:\t4\n";
        assert_eq!(parse_vm_rss(status), Some(12345));
    }

    #[test]
    fn missing_vm_rss_is_none() {
        assert_eq!(parse_vm_rss("Name:\tsummony\nVmPeak:\t  1000 kB\n"), None);
    }
}
