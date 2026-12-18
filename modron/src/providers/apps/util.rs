//! Small helpers for `.desktop` parsing (C3).

use std::collections::HashMap;

use super::entry::AppAction;

/// Strip desktop-file `Exec` field codes (`%f`, `%U`, …) — app actions are
/// launched without file/URI arguments.
pub(super) fn strip_field_codes(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%'
            && matches!(
                chars.peek(),
                Some('f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'c' | 'k')
            )
        {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// Split a desktop-file key into `(base, variant)`: `Name[en]` →
/// `("Name", "en")`; `None` for base keys.
pub(super) fn split_key_variant(key: &str) -> Option<(&str, &str)> {
    let (base, variant) = key.split_once('[')?;
    let variant = variant.strip_suffix(']')?;
    Some((base, variant))
}

/// Split a semicolon list (Keywords/Categories), trimming and dropping
/// empties (categories conventionally end with `;`).
pub(super) fn split_semicolon(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether the entry's `OnlyShowIn`/`NotShowIn` lists match the current
/// desktop (`XDG_CURRENT_DESKTOP`).
pub(super) fn matches_desktop(
    desktop: &str,
    only_show_in: &[String],
    not_show_in: &[String],
) -> bool {
    if !only_show_in.is_empty()
        && !only_show_in
            .iter()
            .any(|d| desktop.to_lowercase().contains(&d.to_lowercase()))
    {
        return false;
    }
    !not_show_in
        .iter()
        .any(|d| desktop.to_lowercase().contains(&d.to_lowercase()))
}

/// Build the entry's named actions from the `Actions=` ids and the
/// collected `Name[act]`/`Exec[act]` variants.
pub(super) fn collect_actions(
    ids: Vec<String>,
    variants: &HashMap<String, HashMap<String, String>>,
) -> Vec<AppAction> {
    ids.into_iter()
        .map(|id| AppAction {
            name: variants
                .get("Name")
                .and_then(|m| m.get(&id))
                .cloned()
                .unwrap_or_else(|| id.clone()),
            exec: variants
                .get("Exec")
                .and_then(|m| m.get(&id))
                .map(|exec| strip_field_codes(exec)),
            id,
        })
        .collect()
}
