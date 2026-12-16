//! The client CLI (B2): the lightweight side of the client–server split.

use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};
use tracing::debug;

use crate::config::Config;
use crate::error::AppError;
use crate::hotkey;
use crate::ipc;
use crate::ipc::client as ipc_client;
use crate::ipc::protocol::Command;
use crate::service;

const IDLE_RSS_BUDGET_MB: u64 = 200;

#[derive(Parser)]
#[command(
    name = "summony",
    version,
    about = "summony — instant launcher (client)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Subcommand)]
enum CliCommand {
    /// Show the launcher (default when no subcommand is given)
    Show,
    /// Check that the daemon is running
    Ping,
    /// Report daemon health, version, and autostart state
    Status,
    /// Report performance budget measurements
    Stats,
    /// Install autostart (systemd user unit, or Hyprland exec-once)
    InstallService,
    /// Hide the launcher window (stays warm)
    Hide,
    /// Close the launcher window (the daemon keeps running)
    Close,
    /// Shut the daemon down
    Shutdown,
    /// Configuration helpers
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Global hotkey registration
    Hotkey {
        #[command(subcommand)]
        command: HotkeyCommand,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the path of the config file
    Path,
}

#[derive(Subcommand)]
enum HotkeyCommand {
    /// Register the configured hotkey with the desktop environment
    Register,
    /// Unregister the hotkey (prints instructions where no D-Bus unbind exists)
    Unregister,
}

/// Run the client CLI.
pub fn run() -> ExitCode {
    crate::logging::init();
    let cli = Cli::parse();
    let command = cli.command.unwrap_or(CliCommand::Show);
    match exec(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("summony: {e}");
            if matches!(e, AppError::Ipc(_)) {
                eprintln!(
                    "hint: the daemon does not appear to be running — \
                     start it with `summony --gapplication-service`"
                );
            }
            ExitCode::FAILURE
        }
    }
}

fn exec(command: CliCommand) -> Result<(), AppError> {
    match command {
        CliCommand::Show => {
            send(Command::Show)?;
            println!("summony shown");
        }
        CliCommand::Ping => {
            let t0 = Instant::now();
            send(Command::Ping)?;
            debug!(elapsed = ?t0.elapsed(), "ping round-trip");
            println!("pong (summony v{})", env!("CARGO_PKG_VERSION"));
        }
        CliCommand::Status => service::status()?,
        CliCommand::Stats => stats()?,
        CliCommand::InstallService => service::install()?,
        CliCommand::Hide => {
            send(Command::Hide)?;
            println!("summony hidden");
        }
        CliCommand::Close => {
            send(Command::Close)?;
            println!("summony window closed");
        }
        CliCommand::Shutdown => {
            send(Command::Shutdown)?;
            println!("summony daemon shutting down");
        }
        CliCommand::Config { command } => match command {
            ConfigCommand::Path => {
                println!("{}", Config::path().display());
            }
        },
        CliCommand::Hotkey { command } => match command {
            HotkeyCommand::Register => hotkey::register(&load_client_config())?,
            HotkeyCommand::Unregister => hotkey::unregister(&load_client_config())?,
        },
    }
    Ok(())
}

/// Connect to the daemon, send `cmd`, and verify the response.
fn send(cmd: Command) -> Result<(), AppError> {
    let socket = ipc::socket_path();
    let t0 = Instant::now();
    let resp = ipc_client::send_command(&socket, cmd)?;
    debug!(elapsed = ?t0.elapsed(), "client connect + send + response");
    if !resp.ok {
        return Err(AppError::ipc(
            resp.error
                .unwrap_or_else(|| "daemon reported an error".to_string()),
        ));
    }
    Ok(())
}

/// Load config for client-side commands; fall back to defaults (A2).
fn load_client_config() -> Config {
    let path = Config::path();
    match Config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("using default config: {e}");
            Config::default()
        }
    }
}

fn stats() -> Result<(), AppError> {
    let socket = ipc::socket_path();
    let resp = ipc_client::send_command(&socket, Command::Stats)?;
    if !resp.ok {
        return Err(AppError::ipc(
            resp.error
                .unwrap_or_else(|| "daemon reported an error".to_string()),
        ));
    }

    let Some(stats) = resp.performance else {
        println!("performance: unavailable (older daemon or not initialized)");
        return Ok(());
    };

    match stats.warm_show_ms {
        Some(ms) => println!("warm show: {ms} ms [{}] (budget < 50 ms)", pass(ms < 50)),
        None => println!("warm show: not measured yet (budget < 50 ms)"),
    }
    match stats.idle_rss_kb {
        Some(kb) => println!(
            "idle RSS: {} MB [{}] (budget < {IDLE_RSS_BUDGET_MB} MB)",
            kb.div_ceil(1024),
            pass(kb < IDLE_RSS_BUDGET_MB * 1024)
        ),
        None => println!("idle RSS: unavailable (budget < {IDLE_RSS_BUDGET_MB} MB)"),
    }
    match (stats.app_index_ms, stats.app_count) {
        (Some(ms), Some(count)) => println!(
            "app index: {ms} ms, {count} apps [{}] (budget < 1000 ms)",
            pass(ms < 1000)
        ),
        (Some(ms), None) => println!(
            "app index: {ms} ms [{}] (budget < 1000 ms)",
            pass(ms < 1000)
        ),
        _ => println!("app index: not measured yet (budget < 1000 ms)"),
    }
    Ok(())
}

fn pass(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}
