//! Global hotkey registration (B3): Hyprland via session-bus D-Bus
//! (`org.hyprland.Hyprland` → `bindexec`), KDE best-effort via KGlobalAccel,
//! printed instructions for GNOME and other compositors.

use std::future::Future;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::AppError;
use tracing::{debug, info};

/// Hyprland's D-Bus API (subset we use).
#[zbus::proxy(
    interface = "org.hyprland.Hyprland1",
    default_service = "org.hyprland.Hyprland",
    default_path = "/Hyprland"
)]
trait Hyprland1 {
    /// Bind an exec command to a keybind (e.g. `Super+D, /bin/summony`).
    fn bindexec(&self, keybind: &str) -> zbus::Result<u32>;
}

/// KDE's KGlobalAccel D-Bus API (subset we use).
#[zbus::proxy(
    interface = "org.kde.KGlobalAccel",
    default_service = "org.kde.KGlobalAccel",
    default_path = "/KGlobalAccel"
)]
trait KGlobalAccel {
    /// Register a component shortcut; returns (id, error string).
    fn register_component_shortcut(
        &self,
        component: &str,
        shortcut: &str,
        description: &str,
        icon: &str,
        context: &str,
        shortcut_type: u32,
    ) -> zbus::Result<(u32, String)>;
    /// Unregister a component shortcut; returns (success, error string).
    fn unregister_component_shortcut(
        &self,
        component: &str,
        shortcut: &str,
        context: &str,
    ) -> zbus::Result<(bool, String)>;
}

/// Run a D-Bus future on a one-shot runtime (B3): the CLI process is
/// short-lived, so a current-thread runtime is all we need.
fn with_session_bus<F, T>(f: F) -> Result<T, AppError>
where
    F: Future<Output = Result<T, zbus::Error>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(AppError::Io)?;
    runtime.block_on(f).map_err(AppError::Dbus)
}

/// Register the configured hotkey for the current desktop environment.
pub fn register(config: &Config) -> Result<(), AppError> {
    let bin = current_exe()?;
    let hotkey = config.hotkey.clone();
    let desktop = desktop_env();
    info!(desktop = %desktop, hotkey = %hotkey, "registering hotkey");

    if desktop.contains("Hyprland") {
        hyprland_register(&hotkey, &bin)
    } else if desktop.contains("KDE") || desktop.contains("Plasma") {
        kde_register(&hotkey, &bin)
    } else if desktop.contains("GNOME") || desktop.contains("Unity") {
        println_gnome_instructions(&hotkey, &bin);
        Ok(())
    } else {
        println_other_instructions(&desktop, &hotkey, &bin);
        Ok(())
    }
}

/// Unregister the hotkey; prints config instructions where no D-Bus unbind
/// exists (B3).
pub fn unregister(config: &Config) -> Result<(), AppError> {
    let bin = current_exe()?;
    let hotkey = config.hotkey.clone();
    let desktop = desktop_env();
    info!(desktop = %desktop, hotkey = %hotkey, "unregistering hotkey");

    if desktop.contains("Hyprland") {
        // Hyprland has no D-Bus unbind for exec binds (B3).
        println!(
            "Hyprland has no D-Bus unbind for exec binds. Remove this line from ~/.config/hypr/hyprland.lua:"
        );
        println!("    {}", hyprland_lua_bind(&hotkey, &bin));
        println!("then reload the config:");
        println!("    hyprctl reload");
        Ok(())
    } else if desktop.contains("KDE") || desktop.contains("Plasma") {
        match kde_unregister(&hotkey) {
            Ok(()) => Ok(()),
            Err(e) => {
                eprintln!("KDE hotkey unregistration failed: {e}");
                println!(
                    "Remove the 'summony' custom shortcut in System Settings → Keyboard → Custom Shortcuts."
                );
                Ok(())
            }
        }
    } else if desktop.contains("GNOME") || desktop.contains("Unity") {
        println!("Remove the custom keybinding (or clear the whole list):");
        println!(
            "    gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings \"[]\""
        );
        Ok(())
    } else {
        println!(
            "No D-Bus hotkey API detected for {desktop}; remove the binding from your compositor config manually."
        );
        Ok(())
    }
}

pub(crate) fn desktop_env() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Unknown".to_string())
}

fn current_exe() -> Result<PathBuf, AppError> {
    std::env::current_exe().map_err(AppError::Io)
}

fn hyprland_register(hotkey: &str, bin: &Path) -> Result<(), AppError> {
    let keybind = format!("{hotkey}, {}", bin.display());
    let config_line = hyprland_lua_bind(hotkey, bin);
    match with_session_bus(async {
        let conn = zbus::Connection::session().await?;
        let proxy = Hyprland1Proxy::new(&conn).await?;
        proxy.bindexec(&keybind).await
    }) {
        Ok(id) => {
            println!("Registered hotkey '{hotkey}' with Hyprland (bind id {id}).");
            println!("To make it persistent, add this to ~/.config/hypr/hyprland.lua:");
            println!("    {config_line}");
        }
        // Some Hyprland builds ship without D-Bus support: degrade to the
        // persistent config line (B3).
        Err(e) => {
            println!("Hyprland's D-Bus API is not available ({e}).");
            println!("Add this to ~/.config/hypr/hyprland.lua instead:");
            println!("    {config_line}");
            println!("then reload the config:");
            println!("    hyprctl reload");
        }
    }
    Ok(())
}

fn hyprland_lua_bind(hotkey: &str, bin: &Path) -> String {
    let mut parts = hotkey.split('+').collect::<Vec<_>>();
    let key = parts.pop().unwrap_or_default();
    let modifiers = parts
        .iter()
        .map(|modifier| {
            if modifier.eq_ignore_ascii_case("control") {
                "CTRL".to_string()
            } else {
                modifier.to_ascii_uppercase()
            }
        })
        .collect::<Vec<_>>()
        .join(" + ");
    let keys = if modifiers.is_empty() {
        key.to_string()
    } else {
        format!("{modifiers} + {key}")
    };
    format!(
        "hl.bind({}, hl.dsp.exec_cmd({}))",
        lua_string(&keys),
        lua_string(&bin.display().to_string())
    )
}

fn lua_string(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

fn kde_register(hotkey: &str, bin: &Path) -> Result<(), AppError> {
    let (success, message) = with_session_bus(async {
        let conn = zbus::Connection::session().await?;
        let proxy = KGlobalAccelProxy::new(&conn).await?;
        match proxy
            .register_component_shortcut(
                "summony",
                hotkey,
                "Show summony launcher",
                "summony",
                "summony",
                0,
            )
            .await
        {
            Ok((id, error)) if error.is_empty() => Ok((
                true,
                format!("Registered hotkey '{hotkey}' with KDE (shortcut id {id})."),
            )),
            Ok((_, error)) => Ok((false, format!("KDE rejected the shortcut: {error}"))),
            Err(e) => Ok((false, format!("KDE hotkey registration failed: {e}"))),
        }
    })?;
    if success {
        println!("{message}");
    } else {
        eprintln!("{message}");
        println_kde_instructions(hotkey, bin);
    }
    Ok(())
}

fn kde_unregister(hotkey: &str) -> Result<(), AppError> {
    let (success, error) = with_session_bus(async {
        let conn = zbus::Connection::session().await?;
        let proxy = KGlobalAccelProxy::new(&conn).await?;
        match proxy
            .unregister_component_shortcut("summony", hotkey, "summony")
            .await
        {
            Ok((true, _)) => Ok((true, String::new())),
            Ok((false, error)) => Ok((false, error)),
            Err(e) => Ok((false, e.to_string())),
        }
    })?;
    if success {
        println!("Unregistered hotkey '{hotkey}' from KDE.");
        Ok(())
    } else {
        Err(AppError::Other(format!("KDE: {error}")))
    }
}

fn println_kde_instructions(hotkey: &str, bin: &Path) {
    println!(
        "Add a custom shortcut in KDE: System Settings → Keyboard → Custom Shortcuts → New → Global Shortcut → Command/URL:"
    );
    println!("    command: {}", bin.display());
    println!("    shortcut: {hotkey}");
}

fn println_gnome_instructions(hotkey: &str, bin: &Path) {
    let binding = format!("<{hotkey}>");
    println!(
        "GNOME has no D-Bus API for custom keybindings. Create one (or use Settings → Keyboard → Custom Shortcuts):"
    );
    println!();
    println!(
        "    gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings \"[/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/summony/]\""
    );
    println!(
        "    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/summony/ name 'summony'"
    );
    println!(
        "    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/summony/ command '{}'",
        bin.display()
    );
    println!(
        "    gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/summony/ binding '{binding}'"
    );
}

fn println_other_instructions(desktop: &str, hotkey: &str, bin: &Path) {
    println!("No D-Bus hotkey API detected for {desktop}. Bind this in your compositor config:");
    println!("    {hotkey} → {}", bin.display());
    debug!("desktop env: {desktop}");
}

#[cfg(test)]
mod tests {
    use super::hyprland_lua_bind;
    use std::path::Path;

    #[test]
    fn hyprland_lua_bind_uses_exec_dispatcher_and_normalizes_modifiers() {
        assert_eq!(
            hyprland_lua_bind("Super+D", Path::new("/usr/bin/summony")),
            "hl.bind(\"SUPER + D\", hl.dsp.exec_cmd(\"/usr/bin/summony\"))"
        );
        assert_eq!(
            hyprland_lua_bind("Control+Shift+Space", Path::new("/usr/bin/summony")),
            "hl.bind(\"CTRL + SHIFT + Space\", hl.dsp.exec_cmd(\"/usr/bin/summony\"))"
        );
    }
}
