//! Tests for the apps provider.

mod actions;
mod index;
mod parse;
mod provider;
mod ranking;
mod watcher;

use std::path::PathBuf;

use super::AppsProvider;
use super::dirs::app_dirs;
use super::entry::AppAction;
use super::index::build_index;
use super::parse::parse_desktop;
use super::util::strip_field_codes;
use super::watch::{affects_index, watcher_config};

/// A minimal `Type=Application` desktop file.
pub(super) const SAMPLE: &str = "\
[Desktop Entry]
Type=Application
Name=Test Editor
GenericName=Text editor
Comment=Edit text files
Keywords=text;editor;writing;
Categories=Utility;TextEditor;
Icon=test-editor
Exec=test-editor %f
";

/// Create a temp dir with an `applications` sub-dir holding `files`.
pub(super) fn temp_app_dir(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("applications");
    std::fs::create_dir_all(&app_dir).unwrap();
    for (name, contents) in files {
        std::fs::write(app_dir.join(name), contents).unwrap();
    }
    (dir, app_dir)
}
