//! Wi-Fi data model (D8): the per-network info, the point-in-time
//! state, and the pure helpers for decoding SSIDs and lock flags.

/// NM AccessPoint flag bits meaning the network requires authentication.
const AP_PRIVACY_BITS: u32 = 0x1 | 0x2 | 0x4; // PRIVACY_WEP | PRIVACY_WPA | PRIVACY_RSN

/// One visible network (D8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NetworkInfo {
    pub(super) ssid: String,
    pub(super) strength: u8,
    pub(super) locked: bool,
}

/// A point-in-time view of the Wi-Fi state (D8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WifiState {
    pub(super) wireless_enabled: bool,
    pub(super) current: Option<String>,
    pub(super) networks: Vec<NetworkInfo>,
}

/// NM AccessPoint SSIDs are UTF-8, sometimes with a trailing NUL.
pub(super) fn ssid_to_string(bytes: &[u8]) -> String {
    let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    String::from_utf8_lossy(trimmed).into_owned()
}

/// Whether an access point requires authentication (D8).
pub(super) fn is_locked(flags: u32) -> bool {
    flags & AP_PRIVACY_BITS != 0
}
