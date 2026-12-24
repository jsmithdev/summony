//! CSS theming (D6): an embedded default stylesheet plus an optional user
//! file (`~/.config/summony/style.css`, or `Config.style_path`),
//! hot-reloaded on change.
//!
//! The embedded default is installed at APPLICATION priority; the user file
//! at USER priority, so any user rule wins. Both are display-scoped
//! providers: the default provider is kept alive by the display (same
//! pattern as `iris::install_css`), the user provider by [`Theme`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::Watcher;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::config::ConfigStore;

/// Embedded default stylesheet (fallback when no user file exists).
pub const DEFAULT_STYLE: &str = include_str!("theme/style.css");

/// Debounce for style-file events (editors often write-then-rename).
const DEBOUNCE: Duration = Duration::from_millis(300);

/// The user stylesheet's path: the `style_path` override, or
/// `~/.config/summony/style.css`.
pub fn user_style_path(style_path: Option<&Path>) -> PathBuf {
    match style_path {
        Some(p) => p.to_path_buf(),
        None => dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("summony")
            .join("style.css"),
    }
}

/// The theme's user CSS provider. The embedded default provider is
/// installed once and kept alive by the display (see `iris::install_css`
/// for the same pattern).
pub struct Theme {
    user_provider: gtk4::CssProvider,
    /// Last loaded contents (`None` when the file was missing), so
    /// duplicate watcher events don't re-apply an unchanged stylesheet.
    last: RefCell<Option<String>>,
}

impl Theme {
    /// Install both providers on the default display and load the user
    /// file if present. Must run on the main (GTK) thread.
    pub fn new(style_path: Option<PathBuf>) -> Self {
        let user_provider = gtk4::CssProvider::new();
        let last = RefCell::new(None);
        if let Some(display) = gtk4::gdk::Display::default() {
            let default_provider = gtk4::CssProvider::new();
            default_provider.load_from_data(DEFAULT_STYLE);
            gtk4::style_context_add_provider_for_display(
                &display,
                &default_provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            // The display holds a reference; the provider is dropped here.

            load_into(
                &user_provider,
                &user_style_path(style_path.as_deref()),
                &last,
            );
            gtk4::style_context_add_provider_for_display(
                &display,
                &user_provider,
                gtk4::STYLE_PROVIDER_PRIORITY_USER,
            );
        }
        Self {
            user_provider,
            last,
        }
    }

    /// (Re)load the user stylesheet from `style_path` (the config
    /// override, or `None` → the default location). Must run on the main
    /// (GTK) thread.
    pub fn reload(&self, style_path: Option<&Path>) {
        load_into(
            &self.user_provider,
            &user_style_path(style_path),
            &self.last,
        );
    }
}

/// Load `path` into `provider`; a missing file clears the provider so the
/// embedded default shows through. Skips the load when the contents are
/// unchanged (watchers can deliver several events per edit). Returns
/// `true` when the provider was updated.
fn load_into(provider: &gtk4::CssProvider, path: &Path, last: &RefCell<Option<String>>) -> bool {
    match std::fs::read_to_string(path) {
        Ok(data) => {
            if last.borrow().as_deref() == Some(data.as_str()) {
                debug!(path = %path.display(), "user stylesheet unchanged — skipping reload");
                return false;
            }
            provider.load_from_data(&data);
            *last.borrow_mut() = Some(data);
            info!(path = %path.display(), "user stylesheet loaded");
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if last.borrow().is_none() {
                return false;
            }
            provider.load_from_data("");
            *last.borrow_mut() = None;
            debug!(path = %path.display(), "no user stylesheet — using embedded default");
            true
        }
        Err(e) => {
            warn!(path = %path.display(), "failed to load user stylesheet: {e}");
            false
        }
    }
}

/// Watch the user stylesheet and reload it (on the GTK main loop) when it
/// changes. `rewatch` carries the new resolved path when the config's
/// `style_path` changes, so the watched directory follows the config.
pub async fn watch_style(
    store: Arc<ConfigStore>,
    cancel: CancellationToken,
    mut rewatch: mpsc::UnboundedReceiver<PathBuf>,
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
            warn!("style watcher unavailable: {e}");
            return;
        }
    };

    let mut path = user_style_path(store.get().style_path.as_deref());
    let mut watched_dir: Option<PathBuf> = None;
    ensure_watched(&mut watcher, &mut watched_dir, &path);
    info!("watching stylesheet for changes: {}", path.display());

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            new_path = rewatch.recv() => {
                let Some(new_path) = new_path else { break };
                path = new_path;
                ensure_watched(&mut watcher, &mut watched_dir, &path);
                reload_main(&store);
            }
            res = rx.recv() => {
                let Some(res) = res else { break };
                match res {
                    Ok(ev) => {
                        // The config may have moved the style file; follow it.
                        let current = user_style_path(store.get().style_path.as_deref());
                        if current != path {
                            path = current;
                            ensure_watched(&mut watcher, &mut watched_dir, &path);
                            continue;
                        }
                        if !ev.paths.iter().any(|p| p == &path) {
                            continue;
                        }
                        tokio::time::sleep(DEBOUNCE).await;
                        reload_main(&store);
                    }
                    Err(e) => warn!("style watcher error: {e}"),
                }
            }
        }
    }
}

/// Watch the directory containing `path` (editors often replace the file
/// with a rename, so the file itself is not watched directly).
fn ensure_watched(watcher: &mut impl Watcher, watched_dir: &mut Option<PathBuf>, path: &Path) {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if watched_dir.as_deref() == Some(dir.as_path()) {
        return;
    }
    if let Some(old) = watched_dir.take()
        && let Err(e) = watcher.unwatch(&old)
    {
        warn!("cannot unwatch style dir {}: {e}", old.display());
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        warn!("cannot create style dir {}: {e}", dir.display());
        return;
    }
    if let Err(e) = watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
        warn!("cannot watch style dir {}: {e}", dir.display());
        return;
    }
    *watched_dir = Some(dir);
}

/// Reload the user stylesheet on the GTK main loop.
fn reload_main(store: &ConfigStore) {
    let style_path = store.get().style_path;
    glib::MainContext::default().invoke(move || {
        let _ = crate::ui::with_state(|s| s.theme.reload(style_path.as_deref()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_style_is_embedded() {
        assert!(DEFAULT_STYLE.contains("--summony-accent"));
        assert!(DEFAULT_STYLE.contains(".summony-window"));
        // The scrim (fullscreen window behind the card) is themed from
        // the same embedded sheet.
        assert!(DEFAULT_STYLE.contains(".summony-scrim"));
        assert!(DEFAULT_STYLE.contains("--summony-scrim"));
    }

    /// The default sheet must parse cleanly on the system GTK: any
    /// unsupported property or value (e.g. a `font-weight` the parser
    /// rejects) is reported through the `parsing-error` signal, not
    /// returned by `load_from_data`.
    #[test]
    fn default_style_has_no_parse_errors() {
        if gtk4::init().is_err() {
            eprintln!("skipping: GTK unavailable (headless)");
            return;
        }
        let provider = gtk4::CssProvider::new();
        let errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = errors.clone();
        provider.connect_parsing_error(move |_provider, _section, error| {
            captured.lock().unwrap().push(error.to_string());
        });
        provider.load_from_data(DEFAULT_STYLE);
        let errors = errors.lock().unwrap();
        assert!(errors.is_empty(), "CSS parse errors: {errors:?}");
    }

    #[test]
    fn user_style_path_defaults_to_config_dir() {
        let p = user_style_path(None);
        assert!(p.ends_with("summony/style.css"));
    }

    #[test]
    fn user_style_path_honors_override() {
        let p = user_style_path(Some(Path::new("/tmp/custom.css")));
        assert_eq!(p, PathBuf::from("/tmp/custom.css"));
    }

    #[test]
    fn load_into_skips_unchanged_contents() {
        if gtk4::init().is_err() {
            eprintln!("skipping: GTK unavailable (headless)");
            return;
        }
        let provider = gtk4::CssProvider::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("style.css");
        std::fs::write(&path, "button { color: red; }").unwrap();
        let last = RefCell::new(None);
        assert!(load_into(&provider, &path, &last));
        assert!(!load_into(&provider, &path, &last));
        std::fs::remove_file(&path).unwrap();
        assert!(load_into(&provider, &path, &last));
        assert!(!load_into(&provider, &path, &last));
    }
}
