//! XDG application directories and `.desktop` discovery (C3).

use std::path::{Path, PathBuf};

/// Maximum recursion depth inside an `applications` directory.
const DIR_DEPTH: u32 = 4;

/// XDG application directories in precedence order (user dir first, C3).
pub fn app_dirs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(user) = dirs::data_dir() {
        out.push(user.join("applications"));
    }
    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .filter(|v: &Vec<PathBuf>| !v.is_empty())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });
    for dir in data_dirs {
        let app = dir.join("applications");
        if !out.contains(&app) {
            out.push(app);
        }
    }
    out
}

/// Collect `*.desktop` files under `dir` (recursively, depth-limited).
pub(super) fn desktop_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > DIR_DEPTH || !dir.is_dir() {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let file_type = entry.file_type().ok();
        match file_type {
            Some(t) if t.is_dir() => desktop_files(&path, depth + 1, out),
            Some(t) if t.is_file() && name.ends_with(".desktop") => out.push(path),
            _ => {}
        }
    }
}
