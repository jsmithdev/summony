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

/// Switch to workspace `id`. Hyprland ≥ 0.5x parses `hyprctl dispatch`
/// arguments as Lua (a shorthand for `hl.dispatch(…)`), so the classic
/// `workspace <id>` syntax is a Lua syntax error; `hl.dsp.focus` is the
/// current API. Non-blocking; called from the GTK main loop.
pub fn dispatch_workspace(id: i32) {
    let cmd = format!(r#"hl.dsp.focus({{ workspace = "{id}" }})"#);
    if let Err(e) = std::process::Command::new("hyprctl")
        .args(["dispatch", &cmd])
        .spawn()
    {
        tracing::warn!("failed to dispatch to workspace {id}: {e}");
    }
}

/// All regular workspaces (id > 0, sorted by id) with the focused one
/// marked, from `hyprctl -j workspaces` + `hyprctl -j activeworkspace`.
async fn workspaces() -> Option<Vec<Workspace>> {
    let (ws_json, active_json) = tokio::join!(
        hyprctl_json(&["-j", "workspaces"]),
        hyprctl_json(&["-j", "activeworkspace"]),
    );
    let ws_json = ws_json?;
    let mut out = parse_workspaces(&ws_json)?;
    // Hyprland 0.5x dropped the per-workspace `focused` field; the
    // focused workspace is reported by `activeworkspace`.
    if let Some(active) = active_json
        && let Some(id) = active.get("id").and_then(|v| v.as_i64())
    {
        apply_focus(&mut out, id as i32);
    }
    Some(out)
}

/// Run `hyprctl <args>` and parse the JSON output.
async fn hyprctl_json(args: &[&str]) -> Option<serde_json::Value> {
    let out = Command::new("hyprctl").args(args).output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// Mark the workspace with `active_id` as focused.
fn apply_focus(ws: &mut [Workspace], active_id: i32) {
    for w in ws.iter_mut() {
        w.focused = w.id == active_id;
    }
}

/// Parse `hyprctl -j workspaces` output; special workspaces (negative
/// ids) are dropped. Hyprland 0.5x no longer reports `focused` per
/// workspace (see `apply_focus`). An entry missing a required field
/// makes the whole response unparseable (`None`), so a malformed poll
/// keeps the previous row instead of rendering a partial one.
fn parse_workspaces(raw: &serde_json::Value) -> Option<Vec<Workspace>> {
    let raw = raw.as_array()?;
    let out: Vec<Workspace> = raw
        .iter()
        .map(|w| {
            Some(Workspace {
                id: w.get("id")?.as_i64()? as i32,
                windows: w.get("windows")?.as_i64()? as i32,
                focused: false,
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
        // Hyprland 0.5x shape: no per-workspace `focused` field.
        let sample = r#"[
            {"id": 1, "name": "1", "windows": 2},
            {"id": 2, "name": "2", "windows": 0},
            {"id": -1, "name": "special", "windows": 0}
        ]"#;
        let raw: serde_json::Value = serde_json::from_str(sample).unwrap();
        let ws = parse_workspaces(&raw).unwrap();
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
                    focused: false
                }
            ]
        );
    }

    #[test]
    fn apply_focus_marks_only_the_active_workspace() {
        let mut ws = vec![
            Workspace {
                id: 1,
                windows: 2,
                focused: false,
            },
            Workspace {
                id: 2,
                windows: 0,
                focused: false,
            },
        ];
        apply_focus(&mut ws, 2);
        assert!(!ws[0].focused);
        assert!(ws[1].focused);
    }

    #[test]
    fn parse_workspaces_rejects_garbage() {
        // Non-array JSON (invalid `hyprctl` output).
        let scalar: serde_json::Value = serde_json::json!(42);
        assert!(parse_workspaces(&scalar).is_none());
        // An entry missing a required field.
        let partial: serde_json::Value = serde_json::json!([{"id": 1}]);
        assert!(parse_workspaces(&partial).is_none());
    }
}
