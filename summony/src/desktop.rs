//! Desktop detection (D3): `XDG_CURRENT_DESKTOP` + `XDG_SESSION_TYPE`
//! → a friendly name for the top bar.

/// Map a (desktop, session type) pair to a friendly name (D3).
///
/// `desktop` is `XDG_CURRENT_DESKTOP` (the first colon-separated value
/// wins, case-insensitive); `session_type` is `XDG_SESSION_TYPE`.
/// Desktop environments get a " on Wayland"/" on X11" suffix; window
/// managers stand alone.
pub fn friendly_name(desktop: Option<&str>, session_type: Option<&str>) -> String {
    let Some(value) = desktop
        .and_then(|d| d.split(':').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return "Unknown".to_string();
    };
    let Some((base, is_de)) = classify(value) else {
        return "Unknown".to_string();
    };
    if is_de {
        match session_type.map(str::to_ascii_lowercase).as_deref() {
            Some("wayland") => return format!("{base} on Wayland"),
            Some("x11") => return format!("{base} on X11"),
            _ => {}
        }
    }
    base.to_string()
}

/// `(display name, is a full desktop environment?)` for a
/// `XDG_CURRENT_DESKTOP` value (D3).
fn classify(desktop: &str) -> Option<(&'static str, bool)> {
    match desktop.to_ascii_lowercase().as_str() {
        // Desktop environments (session-type suffix).
        "gnome" | "x-gnome" | "gnome-classic" | "gnome-flashback" => Some(("GNOME", true)),
        "kde" | "plasma" => Some(("KDE Plasma", true)),
        "cinnamon" | "x-cinnamon" => Some(("Cinnamon", true)),
        "xfce" => Some(("XFCE", true)),
        "mate" => Some(("MATE", true)),
        "budgie" => Some(("Budgie", true)),
        "lxde" => Some(("LXDE", true)),
        "lxqt" => Some(("LXQt", true)),
        "pantheon" => Some(("Pantheon", true)),
        "deepin" => Some(("Deepin", true)),
        "ukui" => Some(("UKUI", true)),
        "unity" => Some(("Unity", true)),
        "cosmic" => Some(("COSMIC", true)),
        "e" | "enlightenment" => Some(("Enlightenment", true)),
        // Window managers (stand alone).
        "sway" => Some(("Sway", false)),
        "hyprland" => Some(("Hyprland", false)),
        "bspwm" => Some(("bspwm", false)),
        "i3" => Some(("i3", false)),
        "openbox" => Some(("Openbox", false)),
        "dwm" => Some(("dwm", false)),
        "awesome" => Some(("Awesome", false)),
        "qtile" => Some(("qtile", false)),
        "river" => Some(("River", false)),
        "wayfire" => Some(("Wayfire", false)),
        "labwc" => Some(("labwc", false)),
        "herbstluftwm" => Some(("Herbstluft", false)),
        "fluxbox" => Some(("Fluxbox", false)),
        "fvwm" => Some(("FVWM", false)),
        "spectrwm" => Some(("spectrwm", false)),
        _ => None,
    }
}

/// Detect the desktop from the environment (D3).
pub fn detect() -> String {
    friendly_name(
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_get_session_suffix() {
        assert_eq!(
            friendly_name(Some("GNOME"), Some("wayland")),
            "GNOME on Wayland"
        );
        assert_eq!(friendly_name(Some("KDE"), Some("x11")), "KDE Plasma on X11");
        assert_eq!(
            friendly_name(Some("gnome-classic"), Some("Wayland")),
            "GNOME on Wayland"
        );
    }

    #[test]
    fn window_managers_stand_alone() {
        assert_eq!(friendly_name(Some("Hyprland"), Some("wayland")), "Hyprland");
        assert_eq!(friendly_name(Some("sway"), Some("wayland")), "Sway");
    }

    #[test]
    fn first_colon_value_wins() {
        assert_eq!(
            friendly_name(Some("GNOME:GNOME-Flashback"), Some("wayland")),
            "GNOME on Wayland"
        );
    }

    #[test]
    fn unknown_and_missing_are_unknown() {
        assert_eq!(
            friendly_name(Some("SomeRandomDE"), Some("wayland")),
            "Unknown"
        );
        assert_eq!(friendly_name(None, Some("wayland")), "Unknown");
        assert_eq!(friendly_name(Some(""), Some("wayland")), "Unknown");
        assert_eq!(friendly_name(None, None), "Unknown");
    }

    #[test]
    fn de_without_known_session_type_has_no_suffix() {
        assert_eq!(friendly_name(Some("XFCE"), Some("headless")), "XFCE");
        assert_eq!(friendly_name(Some("XFCE"), None), "XFCE");
    }
}
