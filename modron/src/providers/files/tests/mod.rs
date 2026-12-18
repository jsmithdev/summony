//! Tests for the files provider.

mod events;
mod external;
mod glob;
mod index;
mod search;
mod tool;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::item::Action;
use crate::query::Query;

use super::FilesProvider;
use super::external::parse_external_paths;
use super::glob::glob_match;
use super::search_tool::{SearchKind, SearchTool, choose_search_tool};

fn make_tree(root: &Path) {
    fs::create_dir_all(root.join("sub").join("deep")).unwrap();
    fs::write(root.join("alpha.txt"), "a").unwrap();
    fs::write(root.join("sub").join("beta.txt"), "b").unwrap();
    fs::write(root.join("sub").join("deep").join("gamma.txt"), "c").unwrap();
    fs::write(root.join(".hidden"), "h").unwrap();
}

fn provider(root: &Path, max_depth: u32, ignore: &[&str]) -> Arc<FilesProvider> {
    let patterns: Vec<String> = ignore.iter().map(|s| s.to_string()).collect();
    FilesProvider::new_with_search_tool(&[root.to_path_buf()], max_depth, &patterns, None)
}

fn empty_search_tool(dir: &Path) -> SearchTool {
    use std::os::unix::fs::PermissionsExt;

    let binary = dir.join("empty-search");
    fs::write(&binary, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    SearchTool {
        binary,
        kind: SearchKind::Baloo,
    }
}

fn query(text: &str) -> Query {
    Query::parse(text, &crate::query::PrefixMap::default_walker())
}

fn event(kind: notify::EventKind, path: &Path) -> notify::Event {
    notify::Event::new(kind).add_path(path.to_path_buf())
}
