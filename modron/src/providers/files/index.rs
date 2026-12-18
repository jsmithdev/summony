//! Build and maintain the local file index (C4).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::glob::glob_match;

/// Walk `roots` (C4): children of a root are depth 1; hidden files,
/// ignored names, and symlinks are skipped.
pub(super) fn build_index(
    roots: &[PathBuf],
    max_depth: u32,
    ignore: &[String],
) -> HashMap<PathBuf, String> {
    let mut index: HashMap<PathBuf, String> = HashMap::new();
    for root in roots {
        walk(root, 1, max_depth, ignore, &mut index);
    }
    index
}

fn walk(
    dir: &Path,
    entry_depth: u32,
    max_depth: u32,
    ignore: &[String],
    index: &mut HashMap<PathBuf, String>,
) {
    if entry_depth > max_depth || !dir.is_dir() {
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
        if ignore.iter().any(|pat| glob_match(pat, &name)) {
            continue;
        }
        let file_type = match entry.file_type().ok() {
            Some(t) => t,
            None => continue,
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            walk(&path, entry_depth + 1, max_depth, ignore, index);
        } else if file_type.is_file() {
            index.insert(path, name);
        }
    }
}

/// Drop `path` and everything indexed beneath it (C4): a removed or
/// renamed directory's children are not reported individually by inotify.
pub(super) fn drop_subtree(index: &mut HashMap<PathBuf, String>, path: &Path) -> usize {
    let stale: Vec<PathBuf> = index
        .keys()
        .filter(|p| p.as_path() != path && p.starts_with(path))
        .cloned()
        .collect();
    let mut dropped = usize::from(index.remove(path).is_some());
    for stale in &stale {
        index.remove(stale);
        dropped += 1;
    }
    dropped
}
