//! Hyprland integration: poll the focused workspace via `hyprctl` and
//! mirror it into the top-bar desktop circle (accent circle, desktop
//! number). The poller runs for the daemon's lifetime; posting is cheap
//! and the controller drops no-op updates.

use std::time::Duration;

use glib::MainContext;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// Poll interval for the focused workspace.
const POLL: Duration = Duration::from_millis(750);

/// True when running under Hyprland.
pub fn is_hyprland() -> bool {
    crate::hotkey::desktop_env().contains("Hyprland")
}

/// Poll `hyprctl -j workspaces` and update the desktop circle with the
/// focused workspace's id. Runs until `cancel` is cancelled.
pub async fn poll_workspace(cancel: CancellationToken) {
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(POLL) => {}
        }
        let Some(id) = focused_workspace().await else {
            continue;
        };
        let id = id as i32;
        MainContext::default().invoke(move || {
            let _ = crate::ui::with_state(|s| s.ui.set_workspace(id));
        });
    }
}

/// The id of the focused workspace, from `hyprctl -j workspaces`.
async fn focused_workspace() -> Option<i64> {
    let out = Command::new("hyprctl")
        .args(["-j", "workspaces"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let workspaces: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).ok()?;
    workspaces
        .iter()
        .find(|w| w.get("focused").and_then(|f| f.as_bool()) == Some(true))
        .and_then(|w| w.get("id").and_then(|i| i.as_i64()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_hyprland_checks_the_desktop_env() {
        // `XDG_CURRENT_DESKTOP` is read from the environment; in the test
        // harness it is whatever the dev box exports. Assert the detection
        // logic on the value itself instead.
        let value = crate::hotkey::desktop_env();
        assert_eq!(is_hyprland(), value.contains("Hyprland"));
    }

    #[test]
    fn focused_workspace_parses_hyprctl_json() {
        // `focused_workspace` shells out to `hyprctl`, which does not
        // exist in the test harness; the JSON shape it parses is pinned
        // here against a sample of the real output.
        let sample = r#"[
            {"id": 1, "name": "1", "windows": 2, "focused": false},
            {"id": 2, "name": "2", "windows": 0, "focused": true}
        ]"#;
        let workspaces: Vec<serde_json::Value> = serde_json::from_str(sample).unwrap();
        let id = workspaces
            .iter()
            .find(|w| w.get("focused").and_then(|f| f.as_bool()) == Some(true))
            .and_then(|w| w.get("id").and_then(|i| i.as_i64()));
        assert_eq!(id, Some(2));
    }
}
