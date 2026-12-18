//! Item action execution (C5, C6, C7, C10): what Enter does.
//!
//! Runs on the main loop thread (GTK objects are `!Send`); the command
//! reaper is pushed to a background thread so the UI never blocks.

use std::process::Stdio;

use gtk4::gdk;
use gtk4::gio;
use gtk4::gio::prelude::*;
use tracing::{debug, warn};

use modron::Action;

/// The shell for command actions: `$SHELL`, else `/bin/sh` (C10).
pub fn shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
}

/// Run `cmd` via `$SHELL -c`, fully detached (C10).
///
/// The process outlives the call: a background thread reaps it and logs
/// the exit status. Failures are logged, never surfaced — the launcher
/// has no place to show them (C10).
pub fn run_command(cmd: &str) -> std::io::Result<()> {
    run_command_with_shell(&shell(), cmd)
}

/// Run `cmd` via `shell -c`, fully detached (C10).
pub fn run_command_with_shell(shell: &str, cmd: &str) -> std::io::Result<()> {
    let cmd = cmd.to_string();
    let mut child = std::process::Command::new(shell)
        .arg("-c")
        .arg(&cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => debug!(cmd = %cmd, "command finished"),
        Ok(status) => warn!(cmd = %cmd, code = ?status.code(), "command failed"),
        Err(e) => warn!(cmd = %cmd, "command wait failed: {e}"),
    });
    Ok(())
}

/// Resolve a desktop id (stored without the `.desktop` suffix, C3) to a
/// [`gio::AppInfo`]. Gio ids include the suffix, so it is appended here.
fn resolve_app(id: &str) -> Option<gio::AppInfo> {
    let desktop_id = format!("{id}.desktop");
    gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some(desktop_id.as_str()))
}

/// Launch an application by desktop id. Main loop thread only.
fn launch_app(id: &str) {
    let Some(app) = resolve_app(id) else {
        warn!(app = %id, "unknown app");
        return;
    };
    if let Err(e) = app.launch(&[], None::<&gio::AppLaunchContext>) {
        warn!(app = %id, "failed to launch app: {e}");
    }
}

/// Execute an item's action (C5/C6/C7/C10). `clipboard` is the GDK
/// clipboard; main loop thread only.
pub fn execute(action: &Action, clipboard: &gdk::Clipboard) {
    match action {
        Action::LaunchApp(id) => launch_app(id),
        // The gio bindings expose no `launch_action`, so the provider
        // resolves the `Exec[act]` command at index time and we run it.
        Action::LaunchAppAction {
            app,
            action_id,
            command,
        } => {
            if let Err(e) = run_command(command) {
                warn!(app = %app, action = %action_id, "failed to run app action: {e}");
            }
        }
        Action::OpenFile(path) => {
            if let Err(e) = webbrowser::open(path.to_string_lossy().as_ref()) {
                warn!(path = %path.display(), "failed to open file: {e}");
            }
        }
        Action::CopyText(text) => {
            clipboard.set_text(text);
        }
        // The full entry text is decoded on demand: list output is
        // truncated (Go cliphist) and may flatten newlines (C7).
        Action::CopyClip { id } => {
            let Some(bin) = crate::engine::find_cliphist() else {
                warn!(id, "cliphist not found — cannot decode clip");
                return;
            };
            match std::process::Command::new(bin)
                .arg("decode")
                .arg(id)
                .output()
            {
                Ok(output) if output.status.success() => {
                    let text = String::from_utf8_lossy(&output.stdout).into_owned();
                    clipboard.set_text(&text);
                }
                Ok(output) => warn!(id, "cliphist decode exited with {}", output.status),
                Err(e) => warn!(id, "cliphist decode failed: {e}"),
            }
        }
        Action::OpenUrl(url) => {
            if let Err(e) = webbrowser::open(url) {
                warn!(url = %url, "failed to open url: {e}");
            }
        }
        Action::RunCommand(cmd) => {
            if let Err(e) = run_command(cmd) {
                warn!(cmd, "failed to spawn command: {e}");
            }
        }
        Action::Custom(_) => {
            warn!("custom actions are not wired up yet");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn run_command_writes_marker_file() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker.txt");
        let cmd = format!("echo hi > '{}'", marker.display());
        run_command_with_shell("/bin/sh", &cmd).unwrap();

        // The reaper is a background thread; poll for the marker.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !marker.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(marker.exists(), "marker file should be written");
        assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "hi");
    }

    #[test]
    fn failing_command_does_not_panic() {
        run_command_with_shell("/bin/sh", "exit 3").unwrap();
        // Give the reaper thread a moment; a non-zero exit must not panic.
        std::thread::sleep(Duration::from_millis(200));
    }

    #[test]
    fn shell_is_never_empty() {
        assert!(!shell().is_empty());
    }
}
