//! Apply notify events to the index incrementally (C4).

use std::path::Path;

use tracing::debug;

use super::FilesProvider;
use super::glob::glob_match;
use super::index::drop_subtree;

impl FilesProvider {
    /// Apply notify events to the index incrementally (C4): creates add,
    /// removes drop (with their subtrees), modifies re-stat — which also
    /// handles renames.
    pub(super) fn apply_events(&self, events: &[notify::Event]) {
        let mut index = self.index.write().unwrap_or_else(|p| p.into_inner());
        let mut changed = 0;
        for event in events {
            for path in &event.paths {
                changed += match event.kind {
                    notify::EventKind::Create(_) => {
                        if let Some(name) = self.file_entry(path)
                            && index.insert(path.clone(), name).is_none()
                        {
                            1
                        } else {
                            0
                        }
                    }
                    notify::EventKind::Remove(_) => drop_subtree(&mut index, path),
                    _ => {
                        // Modify (content, or a rename From/To pair):
                        // re-validate. A path that is gone or is a
                        // directory drops its stale subtree — inotify does
                        // not report per-file changes inside moved or
                        // removed directories.
                        if let Some(name) = self.file_entry(path) {
                            usize::from(index.insert(path.clone(), name).is_none())
                        } else {
                            drop_subtree(&mut index, path)
                        }
                    }
                };
            }
        }
        if changed > 0 {
            debug!(files = index.len(), changed, "files: index updated");
        }
    }

    /// Re-validate `path` against the index rules (C4): a regular file
    /// (no symlinks), not hidden, not ignored, within `max_depth` of one
    /// of the roots. Returns its file name.
    fn file_entry(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?.to_string();
        if name.starts_with('.') {
            return None;
        }
        if self.ignore.iter().any(|pat| glob_match(pat, &name)) {
            return None;
        }
        if !std::fs::symlink_metadata(path).ok()?.is_file() {
            return None;
        }
        self.roots
            .iter()
            .any(|root| {
                path.strip_prefix(root)
                    .ok()
                    .is_some_and(|rel| rel.components().count() as u32 <= self.max_depth)
            })
            .then_some(name)
    }
}
