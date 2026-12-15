//! Files provider (C4): indexes `file_index_dirs` (depth/ignore rules),
//! refreshes incrementally via `notify`, searches with nucleo.

use std::collections::HashMap;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use notify::Watcher;
use nucleo::Matcher;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

use crate::fuzzy;
use crate::item::{Action, Item};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "files";

/// Maximum results returned for a query (C2 caps the final list at 10).
const MAX_RESULTS: usize = 25;

/// Candidate order is intentional: prefer fast filename databases, then
/// desktop indexers. Baloo's `balooctl` commands only manage the index; its
/// dedicated `baloosearch` companion is the query-capable backend.
const SEARCH_TOOLS: &[(&str, SearchKind)] = &[
    ("plocate", SearchKind::Locate),
    ("fsearch-cli", SearchKind::Fsearch),
    ("mlocate", SearchKind::Locate),
    ("locate", SearchKind::Locate),
    ("baloosearch6", SearchKind::Baloo),
    ("baloosearch", SearchKind::Baloo),
    ("tracker3", SearchKind::Tracker),
    ("recollq", SearchKind::Recoll),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchKind {
    Locate,
    Fsearch,
    Baloo,
    Tracker,
    Recoll,
}

#[derive(Clone, Debug)]
struct SearchTool {
    binary: PathBuf,
    kind: SearchKind,
}

impl SearchTool {
    fn discover() -> Option<Self> {
        choose_search_tool(find_executable)
    }

    fn args(&self, query: &str) -> Vec<String> {
        match self.kind {
            SearchKind::Locate => vec![
                "--null".into(),
                "--limit".into(),
                "250".into(),
                query.into(),
            ],
            SearchKind::Fsearch => vec![query.into()],
            SearchKind::Baloo => vec!["--limit".into(), "250".into(), query.into()],
            SearchKind::Tracker => vec![
                "search".into(),
                "--files".into(),
                "--disable-color".into(),
                "--disable-snippets".into(),
                "--limit".into(),
                "250".into(),
                query.into(),
            ],
            SearchKind::Recoll => vec![
                "-b".into(),
                "-n".into(),
                "250".into(),
                "-f".into(),
                query.into(),
            ],
        }
    }
}

fn find_executable(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
        let candidate = dir.join(name);
        let metadata = std::fs::metadata(&candidate).ok()?;
        (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then_some(candidate)
    })
}

fn choose_search_tool(mut lookup: impl FnMut(&str) -> Option<PathBuf>) -> Option<SearchTool> {
    SEARCH_TOOLS.iter().find_map(|(name, kind)| {
        lookup(name).map(|binary| SearchTool {
            binary,
            kind: *kind,
        })
    })
}

/// Files provider (C4).
pub struct FilesProvider {
    /// path → file name.
    index: Arc<RwLock<HashMap<PathBuf, String>>>,
    roots: Vec<PathBuf>,
    max_depth: u32,
    ignore: Vec<String>,
    search_tool: Option<SearchTool>,
    fallback_loaded: Arc<std::sync::OnceLock<()>>,
}

impl FilesProvider {
    /// Build the provider and index `roots` (C4: pre-index at daemon
    /// start — heavy, call via `spawn_blocking`).
    pub fn new(roots: &[PathBuf], max_depth: u32, ignore: &[String]) -> Arc<Self> {
        Self::new_with_search_tool(roots, max_depth, ignore, SearchTool::discover())
    }

    fn new_with_search_tool(
        roots: &[PathBuf],
        max_depth: u32,
        ignore: &[String],
        search_tool: Option<SearchTool>,
    ) -> Arc<Self> {
        let t0 = Instant::now();
        let index = if let Some(tool) = &search_tool {
            info!(binary = %tool.binary.display(), "files: using system search tool");
            HashMap::new()
        } else {
            build_index(roots, max_depth, ignore)
        };
        if search_tool.is_none() {
            info!(files = index.len(), elapsed = ?t0.elapsed(), "files: indexed");
        }
        Arc::new(Self {
            index: Arc::new(RwLock::new(index)),
            roots: roots.to_vec(),
            max_depth,
            ignore: ignore.to_vec(),
            search_tool,
            fallback_loaded: Arc::new(std::sync::OnceLock::new()),
        })
    }

    async fn ensure_fallback_index(&self, cancel: CancellationToken) {
        let roots = self.roots.clone();
        let max_depth = self.max_depth;
        let ignore = self.ignore.clone();
        let index = self.index.clone();
        let initialized = self.fallback_loaded.clone();
        let build = tokio::task::spawn_blocking(move || {
            initialized.get_or_init(|| {
                let built = build_index(&roots, max_depth, &ignore);
                info!(
                    files = built.len(),
                    "files: external search empty; local fallback indexed"
                );
                *index.write().unwrap_or_else(|p| p.into_inner()) = built;
            });
        });
        tokio::select! {
            _ = cancel.cancelled() => {},
            result = build => {
                if let Err(error) = result {
                    tracing::warn!(%error, "files: local fallback indexing failed");
                }
            }
        }
    }

    /// Number of indexed files.
    pub fn len(&self) -> usize {
        self.index.read().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Watch the roots and update the index incrementally (C4).
    pub async fn watch(self: &Arc<Self>, cancel: CancellationToken) {
        if self.search_tool.is_some() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            notify::Config::default().with_event_kinds(notify::EventKindMask::CORE),
        ) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("files: watcher unavailable: {e}");
                return;
            }
        };
        for root in &self.roots {
            if root.is_dir()
                && let Err(e) = watcher.watch(root, notify::RecursiveMode::Recursive)
            {
                tracing::warn!("files: cannot watch {}: {e}", root.display());
            }
        }
        info!("files: watching {} root(s) for changes", self.roots.len());

        let debounce = Duration::from_millis(300);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = rx.recv() => {
                    let Some(res) = res else { break };
                    match res {
                        Ok(event) => {
                            // Debounce, then apply the whole burst (C4).
                            tokio::time::sleep(debounce).await;
                            if cancel.is_cancelled() {
                                break;
                            }
                            let mut batch = vec![event];
                            while let Ok(Ok(more)) = rx.try_recv() {
                                batch.push(more);
                            }
                            self.apply_events(&batch);
                        }
                        Err(e) => tracing::warn!("files: watcher error: {e}"),
                    }
                }
            }
        }
    }

    /// Apply notify events to the index incrementally (C4): creates add,
    /// removes drop (with their subtrees), modifies re-stat — which also
    /// handles renames.
    fn apply_events(&self, events: &[notify::Event]) {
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

async fn search_external(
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

fn parse_external_paths(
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

fn recoll_file_url(line: &str) -> Option<PathBuf> {
    let url_path = line.trim().strip_prefix("file://")?;
    let path = if url_path.starts_with('/') {
        url_path
    } else {
        url_path.strip_prefix("localhost/")?
    };
    let mut decoded = Vec::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(decoded).ok()?))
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

/// Drop `path` and everything indexed beneath it (C4): a removed or
/// renamed directory's children are not reported individually by inotify.
fn drop_subtree(index: &mut HashMap<PathBuf, String>, path: &Path) -> usize {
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

/// Walk `roots` (C4): children of a root are depth 1; hidden files,
/// ignored names, and symlinks are skipped.
fn build_index(roots: &[PathBuf], max_depth: u32, ignore: &[String]) -> HashMap<PathBuf, String> {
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

/// Match `name` against a glob-like pattern: exact when the pattern has
/// no wildcards, else `*` (any run) and `?` (one character).
pub fn glob_match(pattern: &str, name: &str) -> bool {
    if !pattern.contains('*') && !pattern.contains('?') {
        return pattern == name;
    }
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = name.chars().collect();
    let (mut pi, mut si) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = si;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

impl Provider for FilesProvider {
    fn id(&self) -> &str {
        ID
    }

    /// The index can hold hundreds of thousands of paths — the 1 s slow
    /// class (C1) keeps a full scan from timing out on large trees.
    fn speed(&self) -> Speed {
        Speed::Slow
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            // File search is routed via the `/` prefix (C9); bare queries
            // are app search and must not surface files.
            if query.target.as_deref() != Some(ID) {
                return Vec::new();
            }
            if query.is_empty() {
                if self.search_tool.is_some() {
                    self.ensure_fallback_index(cancel.clone()).await;
                }
                let index = self.index.read().unwrap_or_else(|p| p.into_inner());
                return items_from_index(&index, query, cancel);
            }
            if let Some(tool) = &self.search_tool {
                let items =
                    search_external(tool, &query.text, &self.roots, &self.ignore, cancel.clone())
                        .await;
                if !items.is_empty() {
                    return items;
                }
                if cancel.is_cancelled() {
                    return Vec::new();
                }
                self.ensure_fallback_index(cancel.clone()).await;
            }
            // The scan below has no await points, so holding the read
            // guard avoids cloning a potentially huge index per query.
            let index = self.index.read().unwrap_or_else(|p| p.into_inner());
            items_from_index(&index, query, cancel)
        })
    }
}

fn items_from_index(
    index: &HashMap<PathBuf, String>,
    query: &Query,
    cancel: CancellationToken,
) -> Vec<Item> {
    if query.is_empty() {
        let mut paths: Vec<_> = index.iter().collect();
        paths.sort_unstable_by_key(|(path, _)| *path);
        return paths
            .into_iter()
            .take(MAX_RESULTS)
            .enumerate()
            .map(|(rank, (path, name))| file_item(path, name, (MAX_RESULTS - rank) as f64))
            .collect();
    }

    let mut matcher = Matcher::default();
    let mut buf = Vec::new();
    let mut scored: Vec<(u32, &PathBuf, &String)> = Vec::new();
    for (i, (path, name)) in index.iter().enumerate() {
        if i % 256 == 0 && cancel.is_cancelled() {
            return Vec::new();
        }
        let full = path.to_string_lossy();
        if let Some(score) = fuzzy::score(&mut matcher, &query.text, &full, &mut buf) {
            scored.push((score, path, name));
        }
    }
    scored.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    scored
        .into_iter()
        .take(MAX_RESULTS)
        .map(|(score, path, name)| file_item(path, name, score as f64))
        .collect()
}

fn file_item(path: &Path, name: &str, score: f64) -> Item {
    let mut item = Item::new(
        path.to_string_lossy().into_owned(),
        name.to_string(),
        Action::OpenFile(path.to_path_buf()),
    );
    item.subtitle = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned());
    item.score = score;
    item.provider = ID.to_string();
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;
    use std::fs;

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

    #[test]
    fn search_tool_selection_uses_priority_order() {
        let tool = choose_search_tool(|name| {
            matches!(name, "locate" | "plocate" | "tracker3")
                .then(|| PathBuf::from(format!("/bin/{name}")))
        })
        .unwrap();
        assert_eq!(tool.binary, PathBuf::from("/bin/plocate"));
        assert_eq!(tool.kind, SearchKind::Locate);
    }

    #[test]
    fn baloo_control_binaries_are_not_search_backends() {
        let tool = choose_search_tool(|name| {
            matches!(name, "balooctl6" | "balooctl" | "recollq")
                .then(|| PathBuf::from(format!("/bin/{name}")))
        })
        .unwrap();
        assert_eq!(tool.binary, PathBuf::from("/bin/recollq"));
        assert_eq!(tool.kind, SearchKind::Recoll);
    }

    #[test]
    fn baloo_search_cli_is_preferred_over_tracker() {
        let tool = choose_search_tool(|name| {
            matches!(name, "baloosearch6" | "tracker3")
                .then(|| PathBuf::from(format!("/bin/{name}")))
        })
        .unwrap();
        assert_eq!(tool.binary, PathBuf::from("/bin/baloosearch6"));
        assert_eq!(tool.kind, SearchKind::Baloo);
        assert_eq!(tool.args("report"), ["--limit", "250", "report"]);
    }

    #[test]
    fn external_paths_are_decoded_and_restricted_to_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("files");
        fs::create_dir_all(&root).unwrap();
        let matching = root.join("a file.txt");
        fs::write(&matching, "x").unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, "x").unwrap();
        let output = format!(
            "file://{}\nfile://{}\n",
            matching.to_string_lossy().replace(' ', "%20"),
            outside.display()
        );

        let paths = parse_external_paths(SearchKind::Recoll, output.as_bytes(), &[root], &[]);
        assert_eq!(paths, vec![matching]);
    }

    #[test]
    fn slash_only_lists_files() {
        let dir = tempfile::tempdir().unwrap();
        make_tree(dir.path());
        let provider = FilesProvider::new_with_search_tool(
            &[dir.path().to_path_buf()],
            10,
            &[],
            Some(empty_search_tool(dir.path())),
        );
        let items = provider
            .search(&query("/"), CancellationToken::new())
            .block_on();
        assert!(!items.is_empty());
        assert!(
            items
                .iter()
                .all(|item| matches!(item.action, Action::OpenFile(_)))
        );
        assert_eq!(provider.len(), 4);
    }

    #[test]
    fn empty_external_search_falls_back_to_local_index() {
        let dir = tempfile::tempdir().unwrap();
        make_tree(dir.path());
        let tool = empty_search_tool(dir.path());
        let provider =
            FilesProvider::new_with_search_tool(&[dir.path().to_path_buf()], 10, &[], Some(tool));

        let items = provider
            .search(&query("/alpha"), CancellationToken::new())
            .block_on();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "alpha.txt");
        assert_eq!(provider.len(), 4);
    }

    #[test]
    fn index_respects_depth_hidden_and_ignore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        make_tree(root);
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("target").join("ignored.txt"), "x").unwrap();

        let provider = provider(root, 2, &["target"]);
        let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
        let names: Vec<&str> = index.values().map(String::as_str).collect();
        assert!(names.contains(&"alpha.txt"));
        assert!(names.contains(&"beta.txt"));
        assert!(!names.contains(&"gamma.txt"), "depth 3 exceeds max_depth 2");
        assert!(!names.contains(&".hidden"));
        assert!(!names.contains(&"ignored.txt"));
    }

    #[test]
    fn search_finds_by_name_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        make_tree(root);
        let provider = provider(root, 10, &[]);
        let cancel = CancellationToken::new();

        let by_name = provider.search(&query("/beta"), cancel.clone()).block_on();
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].title, "beta.txt");
        let expected = root.join("sub").join("beta.txt");
        assert!(matches!(
            &by_name[0].action,
            Action::OpenFile(p) if p.as_path() == expected.as_path()
        ));
        assert_eq!(by_name[0].id, expected.to_string_lossy().into_owned());
        assert_eq!(
            by_name[0].subtitle.as_deref(),
            Some(root.join("sub").to_string_lossy().as_ref())
        );

        let by_path = provider
            .search(&query("/sub deep"), cancel.clone())
            .block_on();
        assert_eq!(by_path.len(), 1);
        assert_eq!(by_path[0].title, "gamma.txt");

        assert!(
            provider
                .search(&query("/zzzz"), cancel.clone())
                .block_on()
                .is_empty()
        );
        assert!(provider.search(&query(""), cancel).block_on().is_empty());
    }

    #[test]
    fn unprefixed_queries_do_not_list_files() {
        let dir = tempfile::tempdir().unwrap();
        make_tree(dir.path());
        let provider = provider(dir.path(), 10, &[]);
        let cancel = CancellationToken::new();

        // Bare text is app search; the files provider stays silent.
        assert!(
            provider
                .search(&query("alpha"), cancel.clone())
                .block_on()
                .is_empty()
        );
        // A bare `/` (empty text, routed to files) still lists files.
        assert!(!provider.search(&query("/"), cancel).block_on().is_empty());
    }

    #[test]
    fn glob_matching() {
        assert!(glob_match("target", "target"));
        assert!(!glob_match("target", "target2"));
        assert!(glob_match("*.log", "a.log"));
        assert!(!glob_match("*.log", "a.txt"));
        assert!(glob_match("temp?", "temp1"));
        assert!(!glob_match("temp?", "temp12"));
        assert!(glob_match("a*c", "abc"));
        assert!(glob_match("a*c", "ac"));
        assert!(!glob_match("a*c", "ab"));
        assert!(glob_match("*", "anything"));
    }

    fn event(kind: notify::EventKind, path: &Path) -> notify::Event {
        notify::Event::new(kind).add_path(path.to_path_buf())
    }

    #[test]
    fn apply_event_adds_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let provider = provider(root, 10, &[]);

        let new_file = root.join("new.txt");
        fs::write(&new_file, "x").unwrap();
        provider.apply_events(&[event(
            notify::EventKind::Create(notify::event::CreateKind::File),
            &new_file,
        )]);
        {
            let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
            assert!(index.contains_key(&new_file));
        }

        fs::remove_file(&new_file).unwrap();
        provider.apply_events(&[event(
            notify::EventKind::Remove(notify::event::RemoveKind::File),
            &new_file,
        )]);
        let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
        assert!(!index.contains_key(&new_file));
    }

    #[test]
    fn apply_event_drops_subtree_of_removed_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub").join("a.txt"), "x").unwrap();
        let provider = provider(root, 10, &[]);
        assert_eq!(provider.len(), 1);

        fs::remove_dir_all(root.join("sub")).unwrap();
        provider.apply_events(&[event(
            notify::EventKind::Remove(notify::event::RemoveKind::Folder),
            &root.join("sub"),
        )]);
        assert_eq!(provider.len(), 0);
    }

    #[test]
    fn apply_event_renames_via_modify() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = root.join("old.txt");
        let new = root.join("new.txt");
        fs::write(&old, "x").unwrap();
        let provider = provider(root, 10, &[]);
        assert_eq!(provider.len(), 1);

        fs::rename(&old, &new).unwrap();
        // inotify delivers renames as Modify(Name) for old and new paths.
        provider.apply_events(&[
            event(
                notify::EventKind::Modify(notify::event::ModifyKind::Name(
                    notify::event::RenameMode::From,
                )),
                &old,
            ),
            event(
                notify::EventKind::Modify(notify::event::ModifyKind::Name(
                    notify::event::RenameMode::To,
                )),
                &new,
            ),
        ]);
        let index = provider.index.read().unwrap_or_else(|p| p.into_inner());
        assert!(!index.contains_key(&old));
        assert!(index.contains_key(&new));
    }
}
