//! Parse `.desktop` files into app entries (C3).

use std::collections::HashMap;
use std::path::Path;

use super::entry::AppEntry;
use super::util::{collect_actions, matches_desktop, split_key_variant, split_semicolon};

/// Parse a `.desktop` file into an [`AppEntry`]; `None` if it is not a
/// displayable application (C3).
pub(super) fn parse_desktop(path: &Path, data: &str) -> Option<AppEntry> {
    let mut entry = AppEntry {
        id: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string(),
        name: String::new(),
        generic: None,
        comment: None,
        keywords: Vec::new(),
        categories: Vec::new(),
        icon: None,
        exec: None,
        actions: Vec::new(),
    };
    let mut r#type = String::new();
    let mut no_display = false;
    let mut only_show_in: Vec<String> = Vec::new();
    let mut not_show_in: Vec<String> = Vec::new();
    let mut in_entry = false;
    // The id of the `[Desktop Action <id>]` section we are inside, if any.
    let mut action: Option<String> = None;
    // `base[variant]` keys (localized names, per-action `Name[act]`/`Exec[act]`).
    let mut variants: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut actions_list: Vec<String> = Vec::new();

    for line in data.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            action = line
                .strip_prefix("[Desktop Action ")
                .and_then(|s| s.strip_suffix(']'))
                .map(str::to_string);
            continue;
        }
        if !line.contains('=') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if let Some(act) = action.as_deref() {
            // Inside a `[Desktop Action <id>]` section the plain keys
            // belong to that action (the form chromium/brave ship);
            // localized variants (Name[de]=…) are ignored.
            if key == "Name" || key == "Exec" {
                variants
                    .entry(key.to_string())
                    .or_default()
                    .insert(act.to_string(), value.to_string());
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((base, variant)) = split_key_variant(key) {
            // Localized variants (Name[en]=…) are ignored for the base keys,
            // but `Name[act]` labels the entries of `Actions=`.
            variants
                .entry(base.to_string())
                .or_default()
                .insert(variant.to_string(), value.to_string());
            continue;
        }
        match key {
            "Type" => r#type = value.to_string(),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "OnlyShowIn" => only_show_in = split_semicolon(value),
            "NotShowIn" => not_show_in = split_semicolon(value),
            "Actions" => actions_list = split_semicolon(value),
            "Name" | "GenericName" | "Comment" | "Keywords" | "Categories" | "Icon" | "Exec" => {
                match key {
                    "Name" => entry.name = value.to_string(),
                    "GenericName" => entry.generic = Some(value.to_string()),
                    "Comment" => entry.comment = Some(value.to_string()),
                    "Keywords" => entry.keywords = split_semicolon(value),
                    "Categories" => entry.categories = split_semicolon(value),
                    "Icon" => entry.icon = Some(value.to_string()),
                    _ => entry.exec = Some(value.to_string()),
                }
            }
            _ => {}
        }
    }

    if !r#type.is_empty() && r#type != "Application" {
        return None;
    }
    if no_display {
        return None;
    }
    if entry.name.is_empty() {
        entry.name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !matches_desktop(&desktop, &only_show_in, &not_show_in) {
        return None;
    }
    entry.actions = collect_actions(actions_list, &variants);
    Some(entry)
}
