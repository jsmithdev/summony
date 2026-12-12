//! Small platform helpers.

use tracing::{debug, info};

/// Parse the VmRSS value (kB) from `/proc/self/status` content.
fn parse_vm_rss(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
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
