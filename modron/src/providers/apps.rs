//! Applications provider (C3): indexes `.desktop` files from the XDG
//! application directories, pre-indexes at daemon start, and refreshes on
//! file changes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use notify::Watcher;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::fuzzy;
use crate::item::{Action, Item, ItemAction};
use crate::provider::{BoxFuture, Provider, Speed};
use crate::query::Query;
use crate::usage::UsageStats;
use nucleo::Matcher;

/// Provider id (C9 prefix routing, config).
pub const ID: &str = "apps";

/// Maximum recursion depth inside an `applications` directory.
const DIR_DEPTH: u32 = 4;
const NAME_MATCH_BONUS: f64 = 1_000.0;

/// A named entry in a desktop file's `Actions=` list (e.g. Chromium's
/// "New Window" / "New Incognito Window"). `exec` is the field-code-free
/// `Exec[act]` command; `None` means the entry cannot be launched.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AppAction {
    id: String,
    name: String,
    exec: Option<String>,
}

#[derive(Debug, Clone)]
struct AppEntry {
    id: String,
    name: String,
    generic: Option<String>,
    comment: Option<String>,
    keywords: Vec<String>,
    categories: Vec<String>,
    icon: Option<String>,
    exec: Option<String>,
    actions: Vec<AppAction>,
}

/// Indexes installed applications from the XDG app dirs (C3).
pub struct AppsProvider {
    index: Arc<RwLock<Vec<AppEntry>>>,
    dirs: Vec<PathBuf>,
    usage: Arc<UsageStats>,
}

impl AppsProvider {
    /// Build the provider, indexing all XDG app dirs (C3: pre-index at
    /// daemon start).
    pub fn new(usage: Arc<UsageStats>) -> Arc<Self> {
        let dirs = app_dirs();
        Self::with_dirs(dirs, usage)
    }

    /// Build over explicit directories (tests).
    pub fn with_dirs(dirs: Vec<PathBuf>, usage: Arc<UsageStats>) -> Arc<Self> {
        let t0 = Instant::now();
        let index = build_index(&dirs);
        info!(apps = index.len(), elapsed = ?t0.elapsed(), "apps: indexed");
        Arc::new(Self {
            index: Arc::new(RwLock::new(index)),
            dirs,
            usage,
        })
    }

    /// Number of indexed apps.
    pub fn len(&self) -> usize {
        self.index.read().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Watch the app dirs and rebuild the index on change (C3).
    pub async fn watch(self: &Arc<Self>, cancel: CancellationToken) {
        let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            watcher_config(),
        ) {
            Ok(w) => w,
            Err(e) => {
                warn!("apps: watcher unavailable: {e}");
                return;
            }
        };
        for dir in &self.dirs {
            if dir.is_dir()
                && let Err(e) = watcher.watch(dir, notify::RecursiveMode::Recursive)
            {
                warn!("apps: cannot watch {}: {e}", dir.display());
            }
        }
        info!(
            "apps: watching {} dir(s) for .desktop changes",
            self.dirs.len()
        );

        let debounce = Duration::from_millis(300);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = rx.recv() => {
                    let Some(res) = res else { break };
                    match res {
                        Ok(event) if affects_index(&event) => {
                            tokio::time::sleep(debounce).await;
                            if cancel.is_cancelled() {
                                break;
                            }
                            let t0 = Instant::now();
                            let index = build_index(&self.dirs);
                            let count = index.len();
                            *self.index.write().unwrap_or_else(|p| p.into_inner()) = index;
                            debug!(apps = count, elapsed = ?t0.elapsed(), "apps: index refreshed");
                        }
                        Ok(_) => {}
                        Err(e) => warn!("apps: watcher error: {e}"),
                    }
                }
            }
        }
    }

    fn to_item(&self, entry: &AppEntry) -> Item {
        let subtitle = entry.generic.clone().or_else(|| entry.comment.clone());
        let extra_actions = entry
            .actions
            .iter()
            .filter_map(|a| {
                a.exec.as_ref().map(|command| ItemAction {
                    label: a.name.clone(),
                    action: Action::LaunchAppAction {
                        app: entry.id.clone(),
                        action_id: a.id.clone(),
                        command: command.clone(),
                    },
                })
            })
            .collect();
        Item {
            id: entry.id.clone(),
            title: entry.name.clone(),
            subtitle,
            icon: entry.icon.clone(),
            action: Action::LaunchApp(entry.id.clone()),
            score: 0.0,
            provider: ID.to_string(),
            extra_actions,
        }
    }
}

fn watcher_config() -> notify::Config {
    notify::Config::default().with_event_kinds(notify::EventKindMask::CORE)
}

fn affects_index(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Create(_) | notify::EventKind::Modify(_) | notify::EventKind::Remove(_)
    )
}

#[cfg(test)]
mod watcher_event_tests {
    use super::{affects_index, watcher_config};
    use notify::event::{AccessKind, AccessMode, CreateKind, ModifyKind, RemoveKind};
    use notify::{Event, EventKind, RecursiveMode, Watcher};
    use std::time::Duration;

    #[test]
    fn ignores_read_events_but_tracks_changes() {
        for kind in [
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
        ] {
            assert!(!affects_index(&Event::new(kind)));
        }
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Modify(ModifyKind::Any),
            EventKind::Remove(RemoveKind::File),
        ] {
            assert!(affects_index(&Event::new(kind)));
        }
    }

    #[test]
    fn watcher_ignores_reads_and_reports_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.desktop");
        std::fs::write(&path, "original").unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut watcher = notify::RecommendedWatcher::new(sender, watcher_config()).unwrap();
        watcher
            .watch(dir.path(), RecursiveMode::NonRecursive)
            .unwrap();

        std::fs::read_to_string(&path).unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());

        std::fs::write(&path, "updated").unwrap();
        let event = receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        assert!(affects_index(&event));
    }
}

impl Provider for AppsProvider {
    fn id(&self) -> &str {
        ID
    }

    fn speed(&self) -> Speed {
        Speed::Fast
    }

    fn search<'a>(
        &'a self,
        query: &'a Query,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<Item>> {
        Box::pin(async move {
            let index = self.index.read().unwrap_or_else(|p| p.into_inner()).clone();
            if query.is_empty() {
                // Default view (D4): apps by usage, then alphabetical.
                let mut items: Vec<Item> = index.iter().map(|e| self.to_item(e)).collect();
                items.sort_by(|a, b| {
                    let boost_a = self.usage.boost(&a.id);
                    let boost_b = self.usage.boost(&b.id);
                    boost_b
                        .total_cmp(&boost_a)
                        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                });
                return items;
            }

            let mut matcher = Matcher::default();
            let mut buf = Vec::new();
            let mut scored: Vec<(f64, &AppEntry)> = Vec::new();
            for (i, entry) in index.iter().enumerate() {
                if i % 128 == 0 && cancel.is_cancelled() {
                    return Vec::new();
                }
                let name = fuzzy::score(&mut matcher, &query.text, &entry.name, &mut buf);
                let other = entry
                    .generic
                    .as_deref()
                    .and_then(|t| fuzzy::score(&mut matcher, &query.text, t, &mut buf))
                    .or_else(|| {
                        entry
                            .comment
                            .as_deref()
                            .and_then(|t| fuzzy::score(&mut matcher, &query.text, t, &mut buf))
                    })
                    .or_else(|| {
                        fuzzy::score(
                            &mut matcher,
                            &query.text,
                            &entry.keywords.join(" "),
                            &mut buf,
                        )
                    })
                    .or_else(|| {
                        fuzzy::score(
                            &mut matcher,
                            &query.text,
                            &entry.categories.join(" "),
                            &mut buf,
                        )
                    })
                    .or_else(|| fuzzy::score(&mut matcher, &query.text, &entry.id, &mut buf));
                if let Some((score, name_match)) = name
                    .map(|score| (score, true))
                    .or_else(|| other.map(|score| (score, false)))
                {
                    let score = f64::from(score) + if name_match { NAME_MATCH_BONUS } else { 0.0 };
                    scored.push((score, entry));
                }
            }
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            scored
                .into_iter()
                .map(|(score, entry)| {
                    let mut item = self.to_item(entry);
                    item.score = score;
                    item
                })
                .collect()
        })
    }
}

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
fn desktop_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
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

/// Build the app index from `dirs` (higher-precedence dirs win on id
/// clashes, C3).
fn build_index(dirs: &[PathBuf]) -> Vec<AppEntry> {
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

/// Parse a `.desktop` file into an [`AppEntry`]; `None` if it is not a
/// displayable application (C3).
fn parse_desktop(path: &Path, data: &str) -> Option<AppEntry> {
    let mut entry = AppEntry {
        id: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string(),
        name: String::new(),
        generic: None,
        comment: None,
        keywords: Vec::new(),
        categories: Vec::new(),
        icon: None,
        exec: None,
        actions: Vec::new(),
    };
    let mut r#type = String::new();
    let mut no_display = false;
    let mut only_show_in: Vec<String> = Vec::new();
    let mut not_show_in: Vec<String> = Vec::new();
    let mut in_entry = false;
    // The id of the `[Desktop Action <id>]` section we are inside, if any.
    let mut action: Option<String> = None;
    // `base[variant]` keys (localized names, per-action `Name[act]`/`Exec[act]`).
    let mut variants: std::collections::HashMap<String, std::collections::HashMap<String, String>> =
        std::collections::HashMap::new();
    let mut actions_list: Vec<String> = Vec::new();

    for line in data.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            action = line
                .strip_prefix("[Desktop Action ")
                .and_then(|s| s.strip_suffix(']'))
                .map(str::to_string);
            continue;
        }
        if !line.contains('=') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if let Some(act) = action.as_deref() {
            // Inside a `[Desktop Action <id>]` section the plain keys
            // belong to that action (the form chromium/brave ship);
            // localized variants (Name[de]=…) are ignored.
            if key == "Name" || key == "Exec" {
                variants
                    .entry(key.to_string())
                    .or_default()
                    .insert(act.to_string(), value.to_string());
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((base, variant)) = split_key_variant(key) {
            // Localized variants (Name[en]=…) are ignored for the base keys,
            // but `Name[act]` labels the entries of `Actions=`.
            variants
                .entry(base.to_string())
                .or_default()
                .insert(variant.to_string(), value.to_string());
            continue;
        }
        match key {
            "Type" => r#type = value.to_string(),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "OnlyShowIn" => only_show_in = split_semicolon(value),
            "NotShowIn" => not_show_in = split_semicolon(value),
            "Actions" => actions_list = split_semicolon(value),
            "Name" | "GenericName" | "Comment" | "Keywords" | "Categories" | "Icon" | "Exec" => {
                match key {
                    "Name" => entry.name = value.to_string(),
                    "GenericName" => entry.generic = Some(value.to_string()),
                    "Comment" => entry.comment = Some(value.to_string()),
                    "Keywords" => entry.keywords = split_semicolon(value),
                    "Categories" => entry.categories = split_semicolon(value),
                    "Icon" => entry.icon = Some(value.to_string()),
                    _ => entry.exec = Some(value.to_string()),
                }
            }
            _ => {}
        }
    }

    if !r#type.is_empty() && r#type != "Application" {
        return None;
    }
    if no_display {
        return None;
    }
    if entry.name.is_empty() {
        entry.name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !only_show_in.is_empty()
        && !only_show_in
            .iter()
            .any(|d| desktop.to_lowercase().contains(&d.to_lowercase()))
    {
        return None;
    }
    if not_show_in
        .iter()
        .any(|d| desktop.to_lowercase().contains(&d.to_lowercase()))
    {
        return None;
    }
    entry.actions = actions_list
        .into_iter()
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
        .collect();
    Some(entry)
}

/// Strip desktop-file `Exec` field codes (`%f`, `%U`, …) — app actions are
/// launched without file/URI arguments.
fn strip_field_codes(exec: &str) -> String {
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
fn split_key_variant(key: &str) -> Option<(&str, &str)> {
    let (base, variant) = key.split_once('[')?;
    let variant = variant.strip_suffix(']')?;
    Some((base, variant))
}

/// Split a semicolon list (Keywords/Categories), trimming and dropping
/// empties (categories conventionally end with `;`).
fn split_semicolon(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::BlockOnExt;

    const SAMPLE: &str = "\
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

    fn temp_app_dir(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("applications");
        std::fs::create_dir_all(&app_dir).unwrap();
        for (name, contents) in files {
            std::fs::write(app_dir.join(name), contents).unwrap();
        }
        (dir, app_dir)
    }

    #[test]
    fn parses_desktop_file() {
        let path = Path::new("/usr/share/applications/test-editor.desktop");
        let entry = parse_desktop(path, SAMPLE).unwrap();
        assert_eq!(entry.id, "test-editor");
        assert_eq!(entry.name, "Test Editor");
        assert_eq!(entry.generic.as_deref(), Some("Text editor"));
        assert_eq!(entry.comment.as_deref(), Some("Edit text files"));
        assert_eq!(entry.keywords, vec!["text", "editor", "writing"]);
        assert_eq!(entry.categories, vec!["Utility", "TextEditor"]);
        assert_eq!(entry.icon.as_deref(), Some("test-editor"));
        assert_eq!(entry.exec.as_deref(), Some("test-editor %f"));
    }

    // Mirrors the real chromium.desktop: actions in `[Desktop Action
    // <id>]` sections with plain keys (plus localized variants, which
    // must be ignored).
    const SAMPLE_WITH_ACTIONS: &str = "\
[Desktop Entry]
Type=Application
Name=Chromium
Icon=chromium
Exec=chromium
Actions=new-window;new-private-window;

[Desktop Action new-window]
Name=New Window
Name[de]=Neues Fenster
Exec=chromium

[Desktop Action new-private-window]
Name=New Incognito Window
Exec=chromium --incognito
";

    #[test]
    fn parses_desktop_actions() {
        let path = Path::new("/usr/share/applications/chromium.desktop");
        let entry = parse_desktop(path, SAMPLE_WITH_ACTIONS).unwrap();
        assert_eq!(
            entry.actions,
            vec![
                AppAction {
                    id: "new-window".into(),
                    name: "New Window".into(),
                    exec: Some("chromium".into()),
                },
                AppAction {
                    id: "new-private-window".into(),
                    name: "New Incognito Window".into(),
                    exec: Some("chromium --incognito".into()),
                },
            ]
        );
        // The base keys are unaffected by the action sections.
        assert_eq!(entry.name, "Chromium");
        assert_eq!(entry.exec.as_deref(), Some("chromium"));
    }

    #[test]
    fn suffixed_action_keys_are_parsed() {
        // The alternate spec form: `Name[act]`/`Exec[act]` keys in the
        // main section.
        let path = Path::new("/usr/share/applications/x.desktop");
        let entry = parse_desktop(
            path,
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nActions=a;\nName[a]=Do A\nExec[a]=x --a\n",
        )
        .unwrap();
        assert_eq!(
            entry.actions,
            vec![AppAction {
                id: "a".into(),
                name: "Do A".into(),
                exec: Some("x --a".into()),
            }]
        );
    }

    #[test]
    fn action_without_name_falls_back_to_id() {
        let path = Path::new("/usr/share/applications/x.desktop");
        let entry = parse_desktop(
            path,
            "[Desktop Entry]\nType=Application\nName=X\nActions=plain;\n",
        )
        .unwrap();
        assert_eq!(
            entry.actions,
            vec![AppAction {
                id: "plain".into(),
                name: "plain".into(),
                exec: None,
            }]
        );
    }

    #[test]
    fn exec_field_codes_are_stripped() {
        assert_eq!(strip_field_codes("app %f"), "app ");
        assert_eq!(strip_field_codes("app --url %U"), "app --url ");
        assert_eq!(strip_field_codes("app 50%"), "app 50%");
    }

    #[test]
    fn provider_exposes_actions_as_extra_actions() {
        let (_dir, app_dir) = temp_app_dir(&[("chromium.desktop", SAMPLE_WITH_ACTIONS)]);
        let provider = AppsProvider::with_dirs(
            vec![app_dir],
            Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
        );
        let query = Query::parse("chromium", &crate::query::PrefixMap::default_walker());
        let items = provider.search(&query, CancellationToken::new()).block_on();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].extra_actions.len(), 2);
        assert_eq!(items[0].extra_actions[0].label, "New Window");
        assert_eq!(
            items[0].extra_actions[0].action,
            Action::LaunchAppAction {
                app: "chromium".into(),
                action_id: "new-window".into(),
                command: "chromium".into(),
            }
        );
    }

    #[test]
    fn non_application_and_nodisplay_are_skipped() {
        let path = Path::new("/usr/share/applications/x.desktop");
        assert!(parse_desktop(path, "[Desktop Entry]\nType=Link\nName=Link\n").is_none());
        assert!(
            parse_desktop(
                path,
                "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\n"
            )
            .is_none()
        );
        assert!(parse_desktop(path, "[Desktop Entry]\nName=NoType\n").is_some());
    }

    #[test]
    fn missing_name_falls_back_to_file_stem() {
        let path = Path::new("/usr/share/applications/fallback.desktop");
        let entry = parse_desktop(path, "[Desktop Entry]\nType=Application\n").unwrap();
        assert_eq!(entry.name, "fallback");
    }

    #[test]
    fn provider_finds_by_name_keyword_and_category() {
        let (_dir, app_dir) = temp_app_dir(&[("test-editor.desktop", SAMPLE)]);
        let provider = AppsProvider::with_dirs(
            vec![app_dir],
            Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
        );
        assert_eq!(provider.len(), 1);

        let query = |text: &str| Query::parse(text, &crate::query::PrefixMap::default_walker());
        let cancel = CancellationToken::new();

        let by_name = provider
            .search(&query("test edit"), cancel.clone())
            .block_on();
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].title, "Test Editor");
        assert!(matches!(by_name[0].action, Action::LaunchApp(ref id) if id == "test-editor"));
        assert_eq!(by_name[0].icon.as_deref(), Some("test-editor"));

        let by_keyword = provider
            .search(&query("writing"), cancel.clone())
            .block_on();
        assert_eq!(by_keyword.len(), 1);

        let by_category = provider
            .search(&query("texteditor"), cancel.clone())
            .block_on();
        assert_eq!(by_category.len(), 1);

        let miss = provider.search(&query("zzzz"), cancel.clone()).block_on();
        assert!(miss.is_empty());
    }

    #[test]
    fn title_match_ranks_above_metadata_mentions() {
        let metadata_apps: Vec<_> = (0..12)
            .map(|i| {
                let filename = format!("game-{i}.desktop");
                let contents = format!(
                    "[Desktop Entry]\nType=Application\nName=Game {i}\nComment=Available on Steam\n"
                );
                (filename, contents)
            })
            .collect();
        let mut files: Vec<_> = metadata_apps
            .iter()
            .map(|(filename, contents)| (filename.as_str(), contents.as_str()))
            .collect();
        files.push((
            "steam.desktop",
            "[Desktop Entry]\nType=Application\nName=Steam\n",
        ));

        let (_dir, app_dir) = temp_app_dir(&files);
        let provider = AppsProvider::with_dirs(
            vec![app_dir],
            Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
        );
        let query = Query::parse("steam", &crate::query::PrefixMap::default_walker());
        let items = provider.search(&query, CancellationToken::new()).block_on();

        assert_eq!(items[0].title, "Steam");
        assert!(items[0].score > items[1].score);
    }

    #[test]
    fn empty_query_lists_apps() {
        let (_dir, app_dir) = temp_app_dir(&[
            (
                "b.desktop",
                "[Desktop Entry]\nType=Application\nName=Beta\n",
            ),
            (
                "a.desktop",
                "[Desktop Entry]\nType=Application\nName=Alpha\n",
            ),
        ]);
        let provider = AppsProvider::with_dirs(
            vec![app_dir],
            Arc::new(UsageStats::load(PathBuf::from("/nonexistent/usage.json"))),
        );
        let query = Query::parse("", &crate::query::PrefixMap::default_walker());
        let items = provider.search(&query, CancellationToken::new()).block_on();
        assert_eq!(
            items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            vec!["Alpha", "Beta"]
        );
    }

    #[test]
    #[ignore = "manual: probes the real system index"]
    fn probe_real_index_steam() {
        let provider = AppsProvider::new(Arc::new(UsageStats::load(PathBuf::from(
            "/nonexistent/usage.json",
        ))));
        let dirs = app_dirs();
        eprintln!("dirs: {dirs:?}");
        eprintln!("index len: {}", provider.len());
        let query = Query::parse("steam", &crate::query::PrefixMap::default_walker());
        let items = provider.search(&query, CancellationToken::new()).block_on();
        for i in &items {
            eprintln!("{} score={} id={}", i.title, i.score, i.id);
        }
        let query2 = Query::parse("bra", &crate::query::PrefixMap::default_walker());
        let items2 = provider
            .search(&query2, CancellationToken::new())
            .block_on();
        for i in &items2 {
            eprintln!("bra: {} score={} id={}", i.title, i.score, i.id);
        }
    }

    #[test]
    fn user_dir_wins_over_system_dir() {
        let dir = tempfile::tempdir().unwrap();
        let user_dir = dir.path().join("user");
        let system_dir = dir.path().join("system");
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::create_dir_all(&system_dir).unwrap();
        std::fs::write(
            user_dir.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=User App\n",
        )
        .unwrap();
        std::fs::write(
            system_dir.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=System App\n",
        )
        .unwrap();
        let index = build_index(&[user_dir.clone(), system_dir]);
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].name, "User App");
    }
}
