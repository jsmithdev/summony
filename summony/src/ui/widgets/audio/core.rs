//! Audio-source backend: PipeWire sources via `wpctl` (list, default
//! marker, volume) and `pactl` (mute state), with mutations through
//! `wpctl set-default` / `wpctl set-mute`.
//!
//! `wpctl status` is the single source of truth for the source list
//! (friendly names, volume, and the `*` default marker); `pactl list
//! sources` adds the mute state, keyed by the same PipeWire object id.
//! Both are CLI tools (like `hyprctl` for the workspace row), so the
//! widget degrades to an "unavailable" panel when PipeWire/WirePlumber
//! is not running.

use std::collections::HashMap;

use tokio::process::Command;
use tracing::debug;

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
}

/// Read the current audio-source state. Fails when PipeWire/WirePlumber
/// is not running (the widget degrades to an "unavailable" panel). A
/// missing or failing `pactl` (no PulseAudio compat) degrades to an
/// unknown mute state rather than failing the whole read.
pub(super) async fn read_state() -> Result<AudioState, String> {
    let (status, mutes) = tokio::join!(wpctl_status(), pactl_mutes());
    let status = status.map_err(|e| format!("PipeWire is unavailable: {e}"))?;
    let sources = parse_status(&status)
        .into_iter()
        .map(|(id, name, volume, is_default)| SourceInfo {
            id,
            name,
            volume,
            muted: mutes
                .as_ref()
                .and_then(|m| m.get(&id))
                .copied()
                .unwrap_or(false),
            is_default,
        })
        .collect();
    Ok(AudioState { sources })
}

/// Set source `id` as the default input.
pub(super) async fn set_default(id: u32) -> Result<(), String> {
    wpctl(&["set-default", &id.to_string()]).await
}

/// Toggle the mute state of source `id`.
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

/// Mute state per source id, from `pactl list sources`.
async fn pactl_mutes() -> Option<HashMap<u32, bool>> {
    let out = Command::new("pactl")
        .args(["list", "sources"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        debug!("audio: pactl list sources failed; mute state unknown");
        return None;
    }
    Some(parse_mutes(&String::from_utf8_lossy(&out.stdout)))
}

/// Parse `wpctl status`: the audio `Sources:` section's entries
/// (`│  *   57. USB Audio Line Input [vol: 1.00]`) as
/// (id, name, volume, is_default). The `*` marks the default source.
/// The video `Sources:` section (and any other section) is ignored.
pub(super) fn parse_status(raw: &str) -> Vec<(u32, String, f32, bool)> {
    let mut out = Vec::new();
    let mut in_audio = false;
    let mut in_sources = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            // Top-level header (`Audio`, `Video`).
            in_audio = trimmed == "Audio";
            in_sources = false;
            continue;
        }
        if trimmed.ends_with(':') && trimmed.contains('─') {
            // Section header (`├─ Sources:`, `└─ Streams:`, …).
            in_sources = in_audio && trimmed.ends_with("Sources:");
            continue;
        }
        if !in_sources {
            continue;
        }
        // Entry: `│  *   57. USB Audio Line Input [vol: 1.00]`.
        let entry = trimmed.trim_start_matches('│').trim_start();
        let (is_default, entry) = match entry.strip_prefix('*') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, entry),
        };
        let Some((id, rest)) = entry.split_once(". ") else {
            continue;
        };
        let Ok(id) = id.trim().parse::<u32>() else {
            continue;
        };
        let Some(vol_at) = rest.rfind("[vol: ") else {
            continue;
        };
        let name = rest[..vol_at].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let volume = rest[vol_at + "[vol: ".len()..]
            .trim_end_matches(']')
            .parse::<f32>()
            .unwrap_or(1.0);
        out.push((id, name, volume, is_default));
    }
    out
}

/// Parse `pactl list sources`: source id → muted (a `Mute: yes/no` line
/// belongs to the most recent `Source #<id>` header).
pub(super) fn parse_mutes(raw: &str) -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    let mut current: Option<u32> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(id) = trimmed.strip_prefix("Source #") {
            current = id.trim().parse().ok();
        } else if let Some(id) = current {
            match trimmed {
                "Mute: yes" => {
                    out.insert(id, true);
                }
                "Mute: no" => {
                    out.insert(id, false);
                }
                _ => {}
            }
        }
    }
    out
}
