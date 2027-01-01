//! Configuration (A2): TOML at `~/.config/summony/config.toml` with sane
//! defaults, a `ConfigStore` for the live value, and hot-reload on change.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::RwLock;
use std::time::Duration;

use notify::Watcher;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::error::AppError;

/// Sidebar dock position (consumed by M3 widgets; stored from v1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sidebar {
    #[default]
    Left,
    Right,
    None,
}

/// Providers enabled by default in v1 (BACKLOG C1–C10).
pub const DEFAULT_PROVIDERS: &[&str] =
    &["apps", "files", "calculator", "web", "clipboard", "command"];

/// Web search engines enabled by default (C6).
pub const DEFAULT_WEB_ENGINES: &[&str] = &["DuckDuckGo", "Google"];

/// Widgets enabled by default in v1 (M3): the real system widgets; the
/// `demo` stub stays opt-in.
pub const DEFAULT_WIDGETS: &[&str] = &["notifications", "media", "wifi", "bluetooth", "audio"];

/// Default retention cap for the daemon-side notification history store
/// (D15): keep the most recent 500 notifications.
pub const DEFAULT_NOTIFICATION_HISTORY_CAP: usize = 500;

/// Patterns skipped by the file index by default.
pub const DEFAULT_IGNORE: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "__pycache__",
    ".cache",
    ".venv",
];

/// User configuration. Unknown fields are rejected so typos surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Global hotkey, e.g. `Super+D` (used by `summony hotkey`).
    pub hotkey: String,
    /// Widget dock side (M3).
    pub sidebar: Sidebar,
    /// Enabled provider ids.
    pub enabled_providers: Vec<String>,
    /// Enabled widget ids (M3).
    pub enabled_widgets: Vec<String>,
    /// Override for the CSS theme; `None` → `~/.config/summony/style.css`.
    pub style_path: Option<PathBuf>,
    /// Directories walked by the files provider (C4).
    pub file_index_dirs: Vec<PathBuf>,
    /// Maximum depth for the file index (default 10).
    pub file_index_max_depth: u32,
    /// Glob-like patterns skipped by the file index.
    pub file_index_ignore: Vec<String>,
    /// Search engines for the web provider (C6), by name.
    pub web_search_engines: Vec<String>,
    /// Show the clock in 12 h (AM/PM) format; `false` → 24 h.
    pub clock_12h: bool,
    /// Retention cap for the daemon-side notification history store
    /// (D15): keep at most this many entries.
    pub notification_history_cap: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Super+D".to_string(),
            sidebar: Sidebar::default(),
            enabled_providers: DEFAULT_PROVIDERS.iter().map(|s| s.to_string()).collect(),
            enabled_widgets: DEFAULT_WIDGETS.iter().map(|s| s.to_string()).collect(),
            style_path: None,
            file_index_dirs: default_file_index_dirs(),
            file_index_max_depth: 10,
            file_index_ignore: DEFAULT_IGNORE.iter().map(|s| s.to_string()).collect(),
            web_search_engines: DEFAULT_WEB_ENGINES.iter().map(|s| s.to_string()).collect(),
            clock_12h: true,
            notification_history_cap: DEFAULT_NOTIFICATION_HISTORY_CAP,
        }
    }
}

/// XDG user dirs minus caches: home plus the standard user dirs.
fn default_file_index_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in [
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::audio_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
    ]
    .into_iter()
    .flatten()
    {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

impl Config {
    /// Location of the user config file
    /// (`$XDG_CONFIG_HOME/summony/config.toml`).
    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("summony")
            .join("config.toml")
    }

    /// Load config from `path`.
    ///
    /// A missing file yields defaults. A malformed file is an
    /// [`AppError::Config`] — callers log it and fall back to defaults.
    pub fn load(path: &Path) -> Result<Config, AppError> {
        let data = match std::fs::read_to_string(path) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(AppError::Io(e)),
        };
        let cfg: Config = toml::from_str(&data).map_err(|e| AppError::Config {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        Ok(cfg)
    }

    /// Atomically write `config` to `path` (serialize → temp file → rename),
    /// creating the parent directory if needed. The rename is what the
    /// hot-reload watcher picks up.
    pub fn save(path: &Path, config: &Config) -> Result<(), AppError> {
        let data = toml::to_string(config).map_err(|e| AppError::Config {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Thread-safe holder for the live config, swapped on hot-reload.
#[derive(Debug)]
pub struct ConfigStore {
    path: PathBuf,
    inner: RwLock<Config>,
}

impl ConfigStore {
    pub fn new(path: PathBuf, config: Config) -> Self {
        Self {
            path,
            inner: RwLock::new(config),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Snapshot of the current config.
    pub fn get(&self) -> Config {
        self.inner.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Replace the live config (used by the hot-reload watcher).
    pub fn swap(&self, config: Config) {
        let mut w = self.inner.write().unwrap_or_else(|p| p.into_inner());
        *w = config;
    }
}

/// Hot-reload callback (A2): invoked with the new config after a swap.
pub type ReloadCallback = Option<Arc<dyn Fn(&Config) + Send + Sync>>;

/// Watch the config file and hot-reload into `store` on change (A2).
///
/// Watches the containing directory (editors often replace the file) and
/// debounces so a write-then-rename doesn't double-reload. `on_reload`
/// (if given) is invoked with the new config after a successful swap.
pub async fn watch_config(
    store: Arc<ConfigStore>,
    cancel: CancellationToken,
    on_reload: ReloadCallback,
) {
    let (tx, mut rx) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
    let mut watcher = match notify::RecommendedWatcher::new(
        move |res| {
            let _ = tx.send(res);
        },
        notify::Config::default().with_event_kinds(notify::EventKindMask::CORE),
    ) {
        Ok(w) => w,
        Err(e) => {
            warn!("config watcher unavailable: {e}");
            return;
        }
    };

    let dir = store
        .path()
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        warn!("cannot create config dir {}: {e}", dir.display());
        return;
    }
    if let Err(e) = watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
        warn!("cannot watch config dir {}: {e}", dir.display());
        return;
    }
    info!("watching config for changes: {}", store.path().display());

    let debounce = Duration::from_millis(300);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            res = rx.recv() => {
                let Some(res) = res else { break };
                match res {
                    Ok(ev) => {
                        let touched = ev.paths.iter().any(|p| p == store.path());
                        if !touched {
                            continue;
                        }
                        tokio::time::sleep(debounce).await;
                        reload(store.as_ref(), on_reload.as_deref());
                    }
                    Err(e) => warn!("config watcher error: {e}"),
                }
            }
        }
    }
}

/// Reload the config from disk; on error keep the previous value.
fn reload(store: &ConfigStore, on_reload: Option<&(dyn Fn(&Config) + Send + Sync)>) {
    match Config::load(store.path()) {
        Ok(cfg) => {
            let changed = cfg != store.get();
            store.swap(cfg.clone());
            if changed {
                info!("config reloaded: {}", store.path().display());
                if let Some(cb) = on_reload {
                    cb(&cfg);
                }
            }
        }
        Err(e) => warn!("config reload failed, keeping previous config: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(contents: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        if !contents.is_empty() {
            std::fs::write(&path, contents).unwrap();
        }
        (dir, path)
    }

    #[test]
    fn defaults_are_sane() {
        let c = Config::default();
        assert_eq!(c.hotkey, "Super+D");
        assert_eq!(c.sidebar, Sidebar::Left);
        assert_eq!(c.file_index_max_depth, 10);
        assert!(c.enabled_providers.iter().any(|p| p == "apps"));
        assert_eq!(
            c.enabled_widgets,
            DEFAULT_WIDGETS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        assert!(!c.enabled_widgets.iter().any(|w| w == "demo"));
        assert!(!c.file_index_ignore.is_empty());
        assert!(!c.file_index_dirs.is_empty());
        assert!(
            dirs::home_dir().is_none_or(|home| !c.file_index_dirs.contains(&home)),
            "the entire home directory must not be indexed by default"
        );
        assert_eq!(
            c.web_search_engines,
            vec!["DuckDuckGo".to_string(), "Google".to_string()]
        );
        assert!(c.clock_12h, "the 12 h clock is the default");
        assert_eq!(c.notification_history_cap, DEFAULT_NOTIFICATION_HISTORY_CAP);
    }

    #[test]
    fn history_cap_is_configurable() {
        let (_dir, path) = temp_config("notification_history_cap = 42\n");
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.notification_history_cap, 42);
    }

    #[test]
    fn clock_format_is_configurable() {
        let (_dir, path) = temp_config("clock_12h = false\n");
        let cfg = Config::load(&path).unwrap();
        assert!(!cfg.clock_12h);
    }

    #[test]
    fn save_and_load_round_trip() {
        let (dir, path) = temp_config("");
        let c = Config {
            hotkey: "Super+K".to_string(),
            clock_12h: false,
            ..Default::default()
        };
        Config::save(&path, &c).unwrap();
        assert_eq!(Config::load(&path).unwrap(), c);
        // The temp file is cleaned up by the rename.
        assert!(!dir.path().join("config.tmp").exists());
    }

    #[test]
    fn web_engines_are_configurable() {
        let (_dir, path) = temp_config("web_search_engines = [\"Wikipedia\"]\n");
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.web_search_engines, vec!["Wikipedia".to_string()]);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let (_dir, path) = temp_config("");
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn malformed_file_is_an_error() {
        let (_dir, path) = temp_config("this is not toml = =");
        let err = Config::load(&path).unwrap_err();
        assert!(matches!(err, AppError::Config { .. }));
    }

    #[test]
    fn unknown_field_is_rejected() {
        let (_dir, path) = temp_config("bogus_key = 1\n");
        assert!(Config::load(&path).is_err());
    }

    #[test]
    fn partial_file_fills_defaults() {
        let (_dir, path) = temp_config("hotkey = \"Super+Space\"\n");
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.hotkey, "Super+Space");
        assert_eq!(cfg.file_index_max_depth, 10);
        assert_eq!(cfg.sidebar, Sidebar::Left);
    }

    #[test]
    fn round_trip() {
        let c = Config::default();
        let s = toml::to_string(&c).unwrap();
        let c2: Config = toml::from_str(&s).unwrap();
        assert_eq!(c, c2);
    }

    #[test]
    fn store_swap_and_get() {
        let path = PathBuf::from("/nonexistent/config.toml");
        let store = ConfigStore::new(path, Config::default());
        let mut modified = store.get();
        modified.hotkey = "Super+K".to_string();
        store.swap(modified.clone());
        assert_eq!(store.get(), modified);
    }
}
