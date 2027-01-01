//! The daemon: `summony --gapplication-service` (B1, B2, B4).
//!
//! A unique GApplication service: GLib enforces single-instance via D-Bus
//! name ownership and keeps the process resident.
//!
//! GLib service-mode subtleties (verified against GLib 2.90):
//! - `--gapplication-service` does NOT emit `activate`; the primary
//!   instance initializes on `startup` (after D-Bus registration).
//! - A service with a zero use count exits after a 10-second grace
//!   period, so `start()` takes a hold guard that lives for the process
//!   lifetime.
//!
//! The GTK main loop runs on the main thread; IPC, config watching, and
//! signal handling run on a background tokio runtime.

use std::path::PathBuf;
use std::sync::Arc;

use gtk4::gio::{self, prelude::*};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use crate::config::{self, Config, ConfigStore};
use crate::ipc;
use crate::ipc::protocol::Command;
use crate::ui::UiController;

/// GLib application id (D-Bus name for single-instance).
pub const APP_ID: &str = "io.github.summony";

/// Background state kept alive for the process lifetime. The hold guard
/// must outlive `start()`: dropping it would release the use-count hold
/// and let the service's 10-second grace period expire.
struct DaemonState {
    runtime: tokio::runtime::Runtime,
    hold: gio::ApplicationHoldGuard,
    cancel: CancellationToken,
}

// Thread-local because `ApplicationHoldGuard` is not `Send` (it holds a
// weak ref to the non-`Send` application). `start()` runs on the main
// loop thread, which lives for the process lifetime.
std::thread_local! {
    static DAEMON: std::cell::RefCell<Option<DaemonState>> = const { std::cell::RefCell::new(None) };
}

/// Run the daemon until it quits (IPC `shutdown` or SIGTERM).
pub fn run() {
    crate::logging::init();
    info!(
        version = env!("CARGO_PKG_VERSION"),
        "summony daemon starting"
    );

    // Fast single-instance check (B1): a live daemon answers on the socket;
    // otherwise a duplicate launch would wait out GLib's 10-second
    // remote-service grace period before exiting.
    if let Ok(resp) = ipc::client::send_command(&ipc::socket_path(), Command::Ping)
        && resp.ok
    {
        info!("daemon already running — exiting");
        return;
    }

    let app = gtk4::Application::builder().application_id(APP_ID).build();

    // Primary-instance initialization: `startup` fires after D-Bus
    // registration in both service and normal mode (GLib emits no
    // `activate` in service mode).
    app.connect_startup(move |app| {
        start(app);
    });

    // `activate` covers non-service launches and D-Bus activation
    // (`--gapplication-invoke`): the user wants the launcher.
    app.connect_activate(move |_app| {
        debug!("application activated — showing window");
        let t0 = std::time::Instant::now();
        let _ = crate::ui::with_state(|state| state.ui.show(t0));
    });

    app.run();

    // Main loop exited (IPC `shutdown` or SIGTERM): cancel the background
    // tasks, then shut down the runtime and drop the hold guard. Pending
    // tasks are dropped, not awaited. `shutdown_background` does not wait
    // for the tokio worker threads: a plain `drop` or `shutdown_timeout`
    // blocks on workers that never exit (see DECISIONS.md), and the process
    // exits right after anyway.
    let state = DAEMON.with(|d| d.borrow_mut().take());
    if let Some(DaemonState {
        runtime,
        hold,
        cancel,
    }) = state
    {
        cancel.cancel();
        runtime.shutdown_background();
        drop(hold);
        drop(cancel);
    }
    info!("summony daemon stopped");
}

fn start(app: &gtk4::Application) {
    // libadwaita is part of the stack (M2's UI uses it); degrade gracefully
    // if it fails to initialize.
    if let Err(e) = libadwaita::init() {
        warn!("libadwaita init failed: {e} — continuing without it");
    }

    // Iris-reveal stylesheet (one-off feature; D6 user theming will
    // supersede it).
    crate::ui::install_css();

    // Config (A2): surface errors, fall back to defaults.
    let config_path = Config::path();
    let config = match Config::load(&config_path) {
        Ok(c) => {
            info!("loaded config from {}", config_path.display());
            c
        }
        Err(e) => {
            warn!("using default config: {e}");
            Config::default()
        }
    };
    let store = Arc::new(ConfigStore::new(config_path.clone(), config));
    let summary = store.get();
    info!(
        hotkey = %summary.hotkey,
        sidebar = ?summary.sidebar,
        providers = summary.enabled_providers.len(),
        "config summary"
    );
    // D15: the notification history retention cap is config-driven; apply
    // it to the process-wide store (initializes it from disk).
    crate::ui::set_notif_history_cap(summary.notification_history_cap);

    // Background runtime for IPC, config watching, signals, and the query
    // flow (D5): `Engine::query` must run inside a tokio context.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .thread_name("summony-worker")
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            error!("cannot start background runtime: {e}");
            return;
        }
    };
    let cancel = CancellationToken::new();
    let cancel_ipc = cancel.clone();
    let cancel_cfg = cancel.clone();

    // Engine (M2): the GTK-free Modron engine, built from the live
    // config on the background runtime and rebuilt on hot-reload.
    let engine_handle = Arc::new(crate::engine::EngineHandle::new());
    let clipboard_cache = Arc::new(crate::engine::ClipboardCache::new());
    crate::engine::start_clipboard_updates(clipboard_cache.clone());

    // CSS theming (D6): embedded default + user stylesheet, installed on
    // the display. The user file hot-reloads via its own watcher; the
    // config reload callback (below) tells it when `style_path` moves.
    let (style_tx, style_rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let theme = crate::ui::theme::Theme::new(store.get().style_path.clone());

    // Warm window (B4) + query flow (D4/D5). GTK state is installed for
    // the IPC dispatch: gtk4 objects are !Send, so background tasks reach
    // them via the main loop. The UI needs the engine handle and a tokio
    // handle to spawn queries.
    crate::ui::install(crate::ui::GtkState {
        app: app.clone(),
        ui: UiController::new(
            app,
            engine_handle.clone(),
            runtime.handle().clone(),
            store.clone(),
        ),
        theme,
    });

    // A service with a zero use count exits after GLib's 10-second grace
    // period; the guard lives in `DAEMON` for the process lifetime.
    // (Shutdown must quit the main loop directly — see `ui::quit`.)
    let hold = app.hold();

    runtime.spawn(async move {
        let listener = match ipc::bind_listener() {
            Ok(l) => l,
            Err(e) => {
                error!("cannot bind IPC socket: {e}");
                return;
            }
        };
        ipc::serve(listener, cancel_ipc).await;
    });

    let build_store = store.clone();
    let build_handle = engine_handle.clone();
    let build_cache = clipboard_cache.clone();
    runtime.spawn(async move {
        let config = build_store.get();
        let bundle =
            tokio::task::spawn_blocking(move || crate::engine::build(&config, build_cache))
                .await
                .ok()
                .flatten();
        build_handle.install(bundle);
    });

    let style_store = store.clone();
    runtime.spawn(async move {
        // Hot-reload (A2) also rebuilds the engine (M2).
        let on_reload: config::ReloadCallback = Some(Arc::new({
            let handle = engine_handle.clone();
            let cache = clipboard_cache.clone();
            move |config: &Config| {
                let config = config.clone();
                // D15: the history store cap follows config changes.
                crate::ui::set_notif_history_cap(config.notification_history_cap);
                let style_path = config.style_path.clone();
                let handle = handle.clone();
                let cache = cache.clone();
                tokio::spawn(async move {
                    let bundle =
                        tokio::task::spawn_blocking(move || crate::engine::build(&config, cache))
                            .await
                            .ok()
                            .flatten();
                    handle.install(bundle);
                });
                // M3: the sidebar reacts to hot-reload (dock side / enabled
                // widgets).
                glib::MainContext::default().invoke(|| {
                    let _ = crate::ui::with_state(|s| s.ui.on_config_reloaded());
                });
                // D6: the theme follows `style_path` changes.
                let reload_path = style_path.clone();
                glib::MainContext::default().invoke(move || {
                    let _ = crate::ui::with_state(|s| s.theme.reload(reload_path.as_deref()));
                });
                let _ = style_tx.send(crate::ui::theme::user_style_path(style_path.as_deref()));
            }
        }));
        config::watch_config(store, cancel_cfg, on_reload).await;
    });

    let cancel_style = cancel.clone();
    runtime.spawn(async move {
        crate::ui::theme::watch_style(style_store, cancel_style, style_rx).await;
    });

    // Hyprland: mirror the workspaces into the top-bar workspace row
    // (a no-op on other compositors).
    let cancel_hypr = cancel.clone();
    runtime.spawn(async move {
        if crate::hyprland::is_hyprland() {
            crate::hyprland::poll_workspaces(cancel_hypr).await;
        }
    });

    runtime.spawn(async {
        // Clean shutdown on SIGTERM (B1).
        let mut sig = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            Ok(s) => s,
            Err(e) => {
                warn!("cannot watch SIGTERM: {e}");
                return;
            }
        };
        sig.recv().await;
        info!("SIGTERM received — shutting down");
        glib::MainContext::default().invoke(crate::ui::quit);
    });

    // Keep the runtime, hold guard, and cancel token alive for the
    // process lifetime (glib 0.22 has no safe `set_data` to attach them
    // to the app). `run()` cancels the tasks and drops them after the
    // main loop exits.
    DAEMON.with(|d| {
        *d.borrow_mut() = Some(DaemonState {
            runtime,
            hold,
            cancel,
        })
    });

    info!(
        parallelism = ?std::thread::available_parallelism().ok(),
        "daemon ready (socket: {})",
        ipc::socket_path().display()
    );
    crate::sys::log_idle_rss();
}
