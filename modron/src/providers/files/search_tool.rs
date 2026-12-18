//! System search tool discovery (C4): find a query-capable indexer and
//! translate queries into its CLI arguments.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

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
pub(super) enum SearchKind {
    Locate,
    Fsearch,
    Baloo,
    Tracker,
    Recoll,
}

#[derive(Clone, Debug)]
pub(super) struct SearchTool {
    pub(super) binary: PathBuf,
    pub(super) kind: SearchKind,
}

impl SearchTool {
    pub(super) fn discover() -> Option<Self> {
        choose_search_tool(find_executable)
    }

    pub(super) fn args(&self, query: &str) -> Vec<String> {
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

pub(super) fn choose_search_tool(
    mut lookup: impl FnMut(&str) -> Option<PathBuf>,
) -> Option<SearchTool> {
    SEARCH_TOOLS.iter().find_map(|(name, kind)| {
        lookup(name).map(|binary| SearchTool {
            binary,
            kind: *kind,
        })
    })
}
