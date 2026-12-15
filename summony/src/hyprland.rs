//! Hyprland integration: poll workspaces via `hyprctl` and mirror them
//! into the top-bar workspace row (a number per in-use workspace plus
//! one empty slot). The poller runs for the daemon's lifetime; posting
//! is cheap and the controller drops no-op updates.

use std::time::Duration;

use glib::MainContext;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// Poll interval for the workspaces.
const POLL: Duration = Duration::from_millis(750);

/// True when running under Hyprland.
pub fn is_hyprland() -> bool {
    crate::hotkey::desktop_env().contains("Hyprland")
}

/// A Hyprland workspace as reported by `hyprctl -j workspaces`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: i32,
    pub windows: i32,
    pub focused: bool,
}

/// Poll `hyprctl -j workspaces` and update the top-bar workspace row.
/// Runs until `cancel` is cancelled.
pub async fn poll_workspaces(cancel: CancellationToken) {
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(POLL) => {}
        }
        let Some(workspaces) = workspaces().await else {
            continue;
        };
        MainContext::default().invoke(move || {
            let _ = crate::ui::with_state(|s| s.ui.set_workspaces(workspaces));
        });
    }
}

/// Switch to workspace `id` (`hyprctl dispatch workspace <id>`).
/// Non-blocking; called from the GTK main loop.
pub fn dispatch_workspace(id: i32) {
    if let Err(e) = std::process::Command::new("hyprctl")
        .args(["dispatch", "workspace", &id.to_string()])
        .spawn()
    {
        tracing::warn!("failed to dispatch to workspace {id}: {e}");
    }
}

/// All regular workspaces (id > 0, sorted by id), from
/// `hyprctl -j workspaces`.
async fn workspaces() -> Option<Vec<Workspace>> {
    let out = Command::new("hyprctl")
        .args(["-j", "workspaces"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_workspaces(&String::from_utf8_lossy(&out.stdout))
}

/// Parse `hyprctl -j workspaces` output; special workspaces (negative
/// ids) are dropped. An entry missing a required field makes the whole
/// response unparseable (`None`), so a malformed poll keeps the
/// previous row instead of rendering a partial one.
fn parse_workspaces(json: &str) -> Option<Vec<Workspace>> {
    let raw: Vec<serde_json::Value> = serde_json::from_str(json).ok()?;
    let out: Vec<Workspace> = raw
        .iter()
        .map(|w| {
            Some(Workspace {
                id: w.get("id")?.as_i64()? as i32,
                windows: w.get("windows")?.as_i64()? as i32,
                focused: w.get("focused")?.as_bool()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut out: Vec<Workspace> = out.into_iter().filter(|w| w.id > 0).collect();
    out.sort_by_key(|w| w.id);
    Some(out)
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
    fn parse_workspaces_reads_hyprctl_json() {
        // `workspaces` shells out to `hyprctl`, which does not exist in
        // the test harness; the JSON shape it parses is pinned here
        // against a sample of the real output (including a special
        // workspace, which must be dropped).
        let sample = r#"[
            {"id": 1, "name": "1", "windows": 2, "focused": false},
            {"id": 2, "name": "2", "windows": 0, "focused": true},
            {"id": -1, "name": "special", "windows": 0, "focused": false}
        ]"#;
        let ws = parse_workspaces(sample).unwrap();
        assert_eq!(
            ws,
            vec![
                Workspace {
                    id: 1,
                    windows: 2,
                    focused: false
                },
                Workspace {
                    id: 2,
                    windows: 0,
                    focused: true
                }
            ]
        );
    }

    #[test]
    fn parse_workspaces_rejects_garbage() {
        assert!(parse_workspaces("not json").is_none());
        assert!(parse_workspaces("[{\"id\": 1}]").is_none());
    }
}
