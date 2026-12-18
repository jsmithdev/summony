//! Engine wiring (M2): builds the Modron engine from the live config
//! on the background runtime, keeps the provider index watchers alive,
//! and bridges the GDK clipboard into the GTK-free engine.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use gtk4::gdk;
use gtk4::gdk::prelude::*;
use tokio_util::sync::CancellationToken;
use tracing::info;

use crate::config::Config;
use modron::{
    AppsProvider, CalculatorProvider, ClipboardProvider, ClipboardSource, CommandProvider, Engine,
    FilesProvider, Provider, UsageStats, WebProvider, default_path,
};

/// The built engine plus the providers that run background refreshers
/// (M2).
pub struct EngineBundle {
    pub engine: Arc<Engine>,
    pub apps: Option<Arc<AppsProvider>>,
    pub files: Option<Arc<FilesProvider>>,
    pub clipboard: Option<Arc<ClipboardProvider>>,
}

/// Daemon-side handle to the engine (M2).
///
/// The engine is rebuilt on config hot-reload; [`EngineHandle::install`]
/// swaps it in and restarts the provider index watchers.
pub struct EngineHandle {
    engine: RwLock<Option<Arc<Engine>>>,
    watchers: RwLock<Option<CancellationToken>>,
}

impl EngineHandle {
    pub fn new() -> Self {
        Self {
            engine: RwLock::new(None),
            watchers: RwLock::new(None),
        }
    }

    /// The current engine, if built.
    pub fn engine(&self) -> Option<Arc<Engine>> {
        self.engine
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Swap in a freshly built engine and (re)start its index watchers.
    /// Must run on the daemon's tokio runtime.
    pub fn install(&self, bundle: Option<EngineBundle>) {
        // Stop the previous index watchers first.
        if let Some(prev) = self
            .watchers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            prev.cancel();
        }
        let token = CancellationToken::new();
        if let Some(bundle) = &bundle {
            if let Some(apps) = &bundle.apps {
                let apps = apps.clone();
                let cancel = token.clone();
                tokio::spawn(async move {
                    apps.watch(cancel).await;
                });
            }
            if let Some(files) = &bundle.files {
                let files = files.clone();
                let cancel = token.clone();
                tokio::spawn(async move {
                    files.watch(cancel).await;
                });
            }
            if let Some(clipboard) = &bundle.clipboard {
                let clipboard = clipboard.clone();
                let cancel = token.clone();
                tokio::spawn(async move {
                    clipboard.watch(cancel).await;
                });
            }
        }
        *self.watchers.write().unwrap_or_else(|p| p.into_inner()) = Some(token);
        *self.engine.write().unwrap_or_else(|p| p.into_inner()) = bundle.map(|b| b.engine);
        info!("engine installed");
        // Refresh the visible results (D5): the engine (re)built, so the
        // default view may be stale (startup, hot-reload).
        glib::MainContext::default().invoke(|| {
            let _ = crate::ui::with_state(|s| s.ui.on_engine_ready());
        });
    }
}

/// The current clipboard text, cached on the main loop thread so the
/// GTK-free engine can read it (C7).
#[derive(Debug, Clone, Default)]
pub struct ClipboardCache {
    inner: Arc<RwLock<Option<String>>>,
}

impl ClipboardCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, text: Option<String>) {
        *self.inner.write().unwrap_or_else(|p| p.into_inner()) = text;
    }

    pub fn get(&self) -> Option<String> {
        self.inner.read().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl ClipboardSource for ClipboardCache {
    fn current(&self) -> Option<String> {
        self.get()
    }
}

/// Build the engine from `config` (M2). Heavy (filesystem walks) — call
/// via `spawn_blocking`.
pub fn build(config: &Config, clipboard_cache: Arc<ClipboardCache>) -> Option<EngineBundle> {
    let usage = Arc::new(UsageStats::load(default_path()));
    let mut providers: Vec<Arc<dyn Provider>> = Vec::new();
    let mut apps: Option<Arc<AppsProvider>> = None;
    let mut files: Option<Arc<FilesProvider>> = None;
    let mut clipboard: Option<Arc<ClipboardProvider>> = None;

    for id in &config.enabled_providers {
        match id.as_str() {
            "apps" => {
                let started = std::time::Instant::now();
                let provider = AppsProvider::new(usage.clone());
                let app_count = provider.len();
                crate::sys::record_app_index(started.elapsed(), app_count);
                providers.push(provider.clone());
                apps = Some(provider);
            }
            "files" => {
                let provider = FilesProvider::new(
                    &config.file_index_dirs,
                    config.file_index_max_depth,
                    &config.file_index_ignore,
                );
                providers.push(provider.clone());
                files = Some(provider);
            }
            "calculator" => providers.push(CalculatorProvider::new()),
            "web" => providers.push(WebProvider::new(&config.web_search_engines)),
            "clipboard" => {
                let provider = ClipboardProvider::new(find_cliphist(), clipboard_cache.clone());
                providers.push(provider.clone());
                clipboard = Some(provider);
            }
            "command" => providers.push(CommandProvider::new()),
            other => tracing::warn!("unknown provider id {other:?} — skipping"),
        }
    }

    Some(EngineBundle {
        engine: Arc::new(Engine::new(providers, usage)),
        apps,
        files,
        clipboard,
    })
}

/// Locate the `cliphist` binary on PATH (C7).
pub(crate) fn find_cliphist() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("cliphist");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Keep [`ClipboardCache`] in sync with the GDK clipboard (C7).
/// Main loop thread only.
pub fn start_clipboard_updates(cache: Arc<ClipboardCache>) {
    let Some(display) = gdk::Display::default() else {
        tracing::warn!("no display — clipboard updates disabled");
        return;
    };
    let clipboard = display.clipboard();

    // Owns its own clipboard clone so the closure is `'static`.
    let read = {
        let clipboard = clipboard.clone();
        move |cache: Arc<ClipboardCache>| {
            let future = clipboard.read_text_future();
            // `read_text_future` is not `Send`; the callback runs on the
            // main loop thread, so `spawn_local` is the right fit.
            glib::MainContext::default().spawn_local(async move {
                match future.await {
                    Ok(Some(text)) => cache.set(Some(text.to_string())),
                    Ok(None) => cache.set(None),
                    Err(e) => tracing::warn!("clipboard read failed: {e}"),
                }
            });
        }
    };

    read(cache.clone());
    clipboard.connect_changed(move |_cb| {
        read(cache.clone());
    });
    info!("clipboard updates started");
}
