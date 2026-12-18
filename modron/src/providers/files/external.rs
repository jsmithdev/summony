//! External (system) search (C4): run the discovered tool and filter its
//! output to the index roots.

use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;
use tracing::debug;

use crate::item::{Action, Item};

use super::glob::glob_match;
use super::recoll::recoll_file_url;
use super::search_tool::{SearchKind, SearchTool};
use super::{ID, MAX_RESULTS};

pub(super) async fn search_external(
    tool: &SearchTool,
    query: &str,
    roots: &[PathBuf],
    ignore: &[String],
    cancel: CancellationToken,
) -> Vec<Item> {
    let output = tokio::select! {
        _ = cancel.cancelled() => return Vec::new(),
        output = tokio::process::Command::new(&tool.binary)
            .args(tool.args(query))
            .kill_on_drop(true)
            .output() => match output {
                Ok(output) => output,
                Err(error) => {
                    tracing::warn!(binary = %tool.binary.display(), %error, "files: external search failed");
                    return Vec::new();
                }
            },
    };
    if !output.status.success() && !output.stdout.is_empty() {
        debug!(binary = %tool.binary.display(), status = %output.status, "files: search tool returned a non-success status");
    }

    parse_external_paths(tool.kind, &output.stdout, roots, ignore)
        .into_iter()
        .take(MAX_RESULTS)
        .enumerate()
        .map(|(rank, path)| {
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut item = Item::new(
                path.to_string_lossy().into_owned(),
                title,
                Action::OpenFile(path.clone()),
            );
            item.subtitle = path
                .parent()
                .map(|parent| parent.to_string_lossy().into_owned());
            item.score = (MAX_RESULTS - rank) as f64;
            item.provider = ID.to_string();
            item
        })
        .collect()
}

pub(super) fn parse_external_paths(
    kind: SearchKind,
    output: &[u8],
    roots: &[PathBuf],
    ignore: &[String],
) -> Vec<PathBuf> {
    let paths: Vec<PathBuf> = if kind == SearchKind::Locate {
        output
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .map(|entry| PathBuf::from(std::ffi::OsString::from_vec(entry.to_vec())))
            .collect()
    } else {
        String::from_utf8_lossy(output)
            .lines()
            .filter_map(|line| {
                if kind == SearchKind::Recoll {
                    recoll_file_url(line)
                } else {
                    Some(PathBuf::from(line.trim()))
                }
            })
            .collect()
    };

    paths
        .into_iter()
        .filter_map(|path| allowed_result_path(&path, roots, ignore).then_some(path))
        .collect()
}

fn allowed_result_path(path: &Path, roots: &[PathBuf], ignore: &[String]) -> bool {
    path.is_absolute()
        && path.is_file()
        && roots.iter().any(|root| {
            path.strip_prefix(root).is_ok_and(|relative| {
                relative.components().all(|component| {
                    let name = component.as_os_str().to_string_lossy();
                    !name.starts_with('.')
                        && !ignore.iter().any(|pattern| glob_match(pattern, &name))
                })
            })
        })
}
