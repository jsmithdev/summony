//! Autostart & service management (E1): `summony install-service` installs
//! a systemd user unit (or a Hyprland Lua start hook on Hyprland) so the
//! daemon starts at login; `summony status` reports daemon health, version,
//! and autostart state.

use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use crate::error::AppError;
use crate::ipc;
use crate::ipc::client as ipc_client;
use crate::ipc::protocol::Command;
use tracing::info;

/// The systemd user unit name.
const UNIT_NAME: &str = "summony.service";

/// The daemon's command line (used by the unit and the autostart line).
fn daemon_command(bin: &Path) -> String {
    format!("{} --gapplication-service", bin.display())
}

/// Path of the systemd user unit we install.
pub fn unit_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("systemd")
        .join("user")
        .join(UNIT_NAME)
}

/// Path of the Hyprland Lua config.
fn hyprland_lua_config() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("hypr").join("hyprland.lua"))
}

/// True when the summony Lua start hook is already present.
fn hyprland_lua_autostarted(content: &str) -> bool {
    content.contains("-- summony autostart") && content.contains("--gapplication-service")
}

/// Install autostart for the current desktop environment (E1).
pub fn install() -> Result<(), AppError> {
    let bin = std::env::current_exe().map_err(AppError::Io)?;
    let desktop = crate::hotkey::desktop_env();
    info!(desktop = %desktop, "installing autostart");
    if desktop.contains("Hyprland") {
        hyprland_install(&bin)
    } else {
        systemd_install(&bin)
    }
}

/// Add a Lua start hook to hyprland.lua (idempotent).
fn hyprland_install(bin: &Path) -> Result<(), AppError> {
    let config = hyprland_lua_config()
        .ok_or_else(|| AppError::Other("no XDG config directory".to_string()))?;
    let block = format!(
        "-- summony autostart\nhl.on(\"hyprland.start\", function()\n    hl.exec_cmd({})\nend)",
        lua_string(&daemon_command(bin))
    );
    let existing = std::fs::read_to_string(&config).unwrap_or_default();
    if hyprland_lua_autostarted(&existing) {
        println!(
            "Hyprland Lua autostart already configured in {}:",
            config.display()
        );
        println!("    {block}");
        return Ok(());
    }
    if let Some(parent) = config.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&block);
    content.push('\n');
    std::fs::write(&config, content)?;
    println!("Added autostart to {}:", config.display());
    println!("    {block}");
    println!();
    println!("Reload Hyprland to apply (or restart the compositor):");
    println!("    hyprctl reload");
    Ok(())
}

fn lua_string(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

/// Write a systemd user unit, enable it, and start the daemon if it is not
/// already running.
fn systemd_install(bin: &Path) -> Result<(), AppError> {
    let unit = unit_path();
    if let Some(parent) = unit.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = format!(
        "[Unit]\n\
         Description=summony launcher daemon\n\
         \n\
         [Service]\n\
         ExecStart={cmd}\n\
         Restart=on-failure\n\
         RestartSec=1\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        cmd = daemon_command(bin)
    );
    std::fs::write(&unit, content)?;
    println!("Wrote systemd user unit: {}", unit.display());

    run_systemctl(&["--user", "daemon-reload"])?;
    run_systemctl(&["--user", "enable", UNIT_NAME])?;

    if daemon_running() {
        println!("The daemon is already running; the unit will start it on next login.");
    } else {
        run_systemctl(&["--user", "start", UNIT_NAME])?;
        println!("Started the daemon via systemd.");
    }
    Ok(())
}

fn run_systemctl(args: &[&str]) -> Result<(), AppError> {
    let out = StdCommand::new("systemctl").args(args).output()?;
    if !out.status.success() {
        return Err(AppError::Other(format!(
            "systemctl {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// Whether the daemon answers on its socket.
pub fn daemon_running() -> bool {
    matches!(
        ipc_client::send_command(&ipc::socket_path(), Command::Ping),
        Ok(resp) if resp.ok
    )
}

/// Report daemon health, version, and autostart state (E1).
pub fn status() -> Result<(), AppError> {
    println!("summony v{} (client)", env!("CARGO_PKG_VERSION"));
    match ipc_client::send_command(&ipc::socket_path(), Command::Status) {
        Ok(resp) if resp.ok => {
            let version = resp
                .version
                .unwrap_or_else(|| "unknown (older daemon?)".to_string());
            println!("daemon: running (v{version})");
        }
        Ok(resp) => {
            // A daemon that answers but errors on `status` predates it.
            let err = resp.error.unwrap_or_else(|| "unknown".to_string());
            println!("daemon: running (older daemon — restart it for full status: {err})");
        }
        Err(_) => println!("daemon: not running"),
    }
    println!("autostart: {autostart}", autostart = autostart_state());
    Ok(())
}

/// A short description of how the daemon is set to autostart, if it is.
fn autostart_state() -> String {
    if unit_path().exists() {
        let enabled = StdCommand::new("systemctl")
            .args(["--user", "is-enabled", UNIT_NAME])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        return format!("systemd user unit ({UNIT_NAME}, {enabled})");
    }
    if let Some(config) = hyprland_lua_config()
        && let Ok(content) = std::fs::read_to_string(&config)
        && hyprland_lua_autostarted(&content)
    {
        return "Hyprland Lua start hook".to_string();
    }
    "not configured".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_command_includes_service_flag() {
        assert_eq!(
            daemon_command(Path::new("/usr/bin/summony")),
            "/usr/bin/summony --gapplication-service"
        );
    }

    #[test]
    fn hyprland_lua_autostart_detection() {
        assert!(hyprland_lua_autostarted(
            "-- summony autostart\nhl.on(\"hyprland.start\", function()\n    hl.exec_cmd(\"/usr/bin/summony --gapplication-service\")\nend)\n"
        ));
        assert!(!hyprland_lua_autostarted(
            "hl.exec_cmd(\"/usr/bin/summony --gapplication-service\")\n"
        ));
        assert!(!hyprland_lua_autostarted(
            "bind = Super+D, /usr/bin/summony\n"
        ));
    }

    #[test]
    fn unit_path_is_under_user_systemd_dir() {
        let p = unit_path();
        assert!(p.ends_with("systemd/user/summony.service"));
    }
}
