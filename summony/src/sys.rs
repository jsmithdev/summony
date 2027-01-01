//! Small platform helpers.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tracing::{debug, info};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerformanceSnapshot {
    pub warm_show: Option<Duration>,
    pub idle_rss_kb: Option<u64>,
    pub vram_kib: Option<u64>,
    pub app_index: Option<(Duration, usize)>,
}

static PERFORMANCE: Mutex<PerformanceSnapshot> = Mutex::new(PerformanceSnapshot {
    warm_show: None,
    idle_rss_kb: None,
    vram_kib: None,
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
    stats.vram_kib = read_vram_kib();
    stats
}

fn parse_vram_clients<'a>(entries: impl Iterator<Item = &'a str>) -> Option<u64> {
    let mut clients = HashMap::new();
    for entry in entries {
        let field = |key: &str| {
            entry.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                (name == key).then_some(value.trim())
            })
        };
        let (Some(device), Some(client), Some(memory)) = (
            field("drm-pdev"),
            field("drm-client-id"),
            field("drm-resident-vram"),
        ) else {
            continue;
        };
        let mut parts = memory.split_whitespace();
        let Some(kib) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        let valid_unit = match parts.next() {
            Some("KiB") => true,
            None => kib == 0,
            _ => false,
        };
        if !valid_unit || parts.next().is_some() {
            continue;
        }
        clients
            .entry((device, client))
            .and_modify(|previous: &mut u64| *previous = (*previous).max(kib))
            .or_insert(kib);
    }
    if clients.is_empty() {
        None
    } else {
        clients
            .values()
            .try_fold(0u64, |sum, value| sum.checked_add(*value))
    }
}

fn read_vram_kib() -> Option<u64> {
    let entries: Vec<String> = std::fs::read_dir("/proc/self/fdinfo")
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    parse_vram_clients(entries.iter().map(String::as_str))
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
    use super::{parse_vm_rss, parse_vram_clients};

    #[test]
    fn parses_vm_rss() {
        let status = "Name:\tsummony\nVmPeak:\t  1000 kB\nVmRSS:\t  12345 kB\nThreads:\t4\n";
        assert_eq!(parse_vm_rss(status), Some(12345));
    }

    #[test]
    fn missing_vm_rss_is_none() {
        assert_eq!(parse_vm_rss("Name:\tsummony\nVmPeak:\t  1000 kB\n"), None);
    }

    #[test]
    fn sums_resident_vram_once_per_device_and_client() {
        let first = "drm-pdev: 0000:03:00.0\ndrm-client-id: 1\ndrm-resident-vram: 1024 KiB\n";
        let duplicate = "drm-pdev: 0000:03:00.0\ndrm-client-id: 1\ndrm-resident-vram: 1024 KiB\n";
        let other = "drm-pdev: 0000:04:00.0\ndrm-client-id: 1\ndrm-resident-vram: 512 KiB\n";
        assert_eq!(
            parse_vram_clients([first, duplicate, other].into_iter()),
            Some(1536)
        );
    }

    #[test]
    fn unsupported_or_invalid_vram_is_unavailable() {
        assert_eq!(
            parse_vram_clients(["drm-memory-vram: 500 KiB"].into_iter()),
            None
        );
        let invalid = "drm-pdev: gpu\ndrm-client-id: 1\ndrm-resident-vram: 5 MB\n";
        assert_eq!(parse_vram_clients([invalid].into_iter()), None);
        let unitless = "drm-pdev: gpu\ndrm-client-id: 1\ndrm-resident-vram: 5\n";
        assert_eq!(parse_vram_clients([unitless].into_iter()), None);
        let zero_invalid = "drm-pdev: gpu\ndrm-client-id: 1\ndrm-resident-vram: 0 MB\n";
        assert_eq!(parse_vram_clients([zero_invalid].into_iter()), None);
    }

    #[test]
    fn zero_resident_vram_is_available() {
        let entry = "drm-pdev: gpu\ndrm-client-id: 1\ndrm-resident-vram: 0\n";
        assert_eq!(parse_vram_clients([entry].into_iter()), Some(0));
    }
}
