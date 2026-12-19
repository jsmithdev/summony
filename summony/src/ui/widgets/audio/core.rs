//! Audio backend: PipeWire devices via `wpctl` (list, default
//! marker, volume) and `pactl` (mute state), with mutations through
//! `wpctl set-default` / `wpctl set-mute`.
//!
//! `wpctl status` is the single source of truth for the device lists
//! (friendly names, volume, and the `*` default marker); `pactl list
//! sources` and `pactl list sinks` add mute state by PipeWire object id.
//! Both are CLI tools (like `hyprctl` for the workspace row), so the
//! widget degrades to an "unavailable" panel when PipeWire/WirePlumber
//! is not running.

use std::collections::HashMap;

use tokio::process::Command;
use tracing::debug;

use super::parse::{parse_mutes, parse_sinks, parse_status};

/// One visible audio source (a point-in-time read).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SourceInfo {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) volume: f32,
    pub(super) muted: bool,
    pub(super) is_default: bool,
}

/// A point-in-time view of the audio-source state.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct AudioState {
    pub(super) sources: Vec<SourceInfo>,
    pub(super) sinks: Vec<SourceInfo>,
}

/// Read the current audio-source state. Fails when PipeWire/WirePlumber
/// is not running (the widget degrades to an "unavailable" panel). A
/// missing or failing `pactl` (no PulseAudio compat) degrades to an
/// unknown mute state rather than failing the whole read.
pub(super) async fn read_state() -> Result<AudioState, String> {
    let (status, source_mutes, sink_mutes) =
        tokio::join!(wpctl_status(), pactl_mutes("sources"), pactl_mutes("sinks"));
    let status = status.map_err(|e| format!("PipeWire is unavailable: {e}"))?;
    let sources = devices(parse_status(&status), source_mutes.as_ref());
    let sinks = devices(parse_sinks(&status), sink_mutes.as_ref());
    Ok(AudioState { sources, sinks })
}

pub(super) fn devices(
    entries: Vec<(u32, String, f32, bool)>,
    mutes: Option<&HashMap<u32, bool>>,
) -> Vec<SourceInfo> {
    entries
        .into_iter()
        .map(|(id, name, volume, is_default)| SourceInfo {
            id,
            name,
            volume,
            muted: mutes.and_then(|m| m.get(&id)).copied().unwrap_or(false),
            is_default,
        })
        .collect()
}

/// Set device `id` as the default input or output.
pub(super) async fn set_default(id: u32) -> Result<(), String> {
    wpctl(&["set-default", &id.to_string()]).await
}

/// Toggle the mute state of device `id`.
pub(super) async fn toggle_mute(id: u32) -> Result<(), String> {
    wpctl(&["set-mute", &id.to_string(), "toggle"]).await
}

/// Run `wpctl <args>`, surfacing stderr on failure.
async fn wpctl(args: &[&str]) -> Result<(), String> {
    let out = Command::new("wpctl")
        .args(args)
        .output()
        .await
        .map_err(|e| format!("wpctl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

/// Run `wpctl status` and return its tree output.
async fn wpctl_status() -> Result<String, String> {
    let out = Command::new("wpctl")
        .arg("status")
        .output()
        .await
        .map_err(|e| format!("wpctl not found: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Mute state per device id, from `pactl`.
async fn pactl_mutes(kind: &str) -> Option<HashMap<u32, bool>> {
    let out = Command::new("pactl")
        .args(["list", kind])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        debug!(kind, "audio: pactl list failed; mute state unknown");
        return None;
    }
    Some(parse_mutes(&String::from_utf8_lossy(&out.stdout)))
}
