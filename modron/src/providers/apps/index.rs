//! Build the app index from the XDG app dirs (C3).

use std::path::PathBuf;

use tracing::debug;

use super::dirs::desktop_files;
use super::entry::AppEntry;
use super::parse::parse_desktop;

/// Build the app index from `dirs` (higher-precedence dirs win on id
/// clashes, C3).
pub(super) fn build_index(dirs: &[PathBuf]) -> Vec<AppEntry> {
    let mut by_id: std::collections::HashMap<String, AppEntry> = std::collections::HashMap::new();
    for dir in dirs {
        let mut files = Vec::new();
        desktop_files(dir, 0, &mut files);
        for path in files {
            let data = match std::fs::read_to_string(&path) {
                Ok(d) => d,
                Err(e) => {
                    debug!("apps: cannot read {}: {e}", path.display());
                    continue;
                }
            };
            if let Some(entry) = parse_desktop(&path, &data) {
                by_id.entry(entry.id.clone()).or_insert(entry);
            }
        }
    }
    let mut out: Vec<AppEntry> = by_id.into_values().collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}
