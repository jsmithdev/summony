//! summony — instant all-in-one launcher for Linux (Wayland-first, Hyprland
//! first-class).
//!
//! Single binary, two modes:
//! - `summony --gapplication-service` — the daemon: a persistent GApplication
//!   service that keeps the GTK4 layer-shell window warm and serves IPC.
//! - `summony [show|ping|status|hide|close|shutdown|install-service|config|
//!   hotkey]` — the lightweight client; the default (no subcommand) is
//!   `show`.

mod actions;
mod cli;
mod clock;
mod config;
mod daemon;
mod desktop;
mod engine;
mod error;
mod hotkey;
mod hyprland;
mod ipc;
mod logging;
mod search;
mod service;
mod sys;
#[path = "ui/mod.rs"]
mod ui;

fn main() -> std::process::ExitCode {
    // GLib consumes `--gapplication-service` itself, so detect it before
    // handing the arguments to clap.
    let args: Vec<String> = std::env::args().collect();
    if args
        .iter()
        .any(|a| a == "--gapplication-service" || a == "--gapplication-invoke")
    {
        daemon::run();
        std::process::ExitCode::SUCCESS
    } else {
        cli::run()
    }
}
