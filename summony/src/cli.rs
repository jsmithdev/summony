//! The client CLI (B2): the lightweight side of the client–server split.

use std::process::ExitCode;
use std::time::Instant;

use clap::{Args, Parser, Subcommand};
use tracing::debug;

use crate::config::Config;
use crate::error::AppError;
use crate::hotkey;
use crate::ipc;
use crate::ipc::client as ipc_client;
use crate::ipc::protocol::{Command, ShowTarget, ShowView};
use crate::service;

const IDLE_RSS_BUDGET_MB: u64 = 200;

#[derive(Parser, Debug)]
#[command(
    name = "summony",
    version,
    about = "summony — instant launcher (client)"
)]
struct Cli {
    #[command(flatten)]
    show: ShowOptions,
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Args, Clone, Debug, Default)]
struct ShowOptions {
    /// Open with the clipboard query prefix (`:`)
    #[arg(long, global = true, conflicts_with_all = ["files", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio"])]
    clipboard: bool,
    /// Open with the files query prefix (`/`)
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio"])]
    files: bool,
    /// Open with the calculator query prefix (`=`)
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "command", "web", "bluetooth", "wifi", "media", "audio"])]
    calculator: bool,
    /// Open with the command query prefix (`!`)
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "web", "bluetooth", "wifi", "media", "audio"])]
    command: bool,
    /// Open with the web query prefix (`@`)
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "bluetooth", "wifi", "media", "audio"])]
    web: bool,
    /// Open the Bluetooth main view
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "web", "wifi", "media", "audio"])]
    bluetooth: bool,
    /// Open the Wi-Fi main view
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "web", "bluetooth", "media", "audio"])]
    wifi: bool,
    /// Open the Media main view
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "audio"])]
    media: bool,
    /// Open the Audio main view
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "media"])]
    audio: bool,

    /// Target application to show (overrides config)
    #[arg(short, long)]
    target: Option<String>,

    /// Do not launch if the target is already running
    #[arg(long)]
    no_launch: bool,

    /// Do not focus the window if it is already running
    #[arg(long)]
    no_focus: bool,
}

#[derive(Subcommand, Debug)]
enum CliCommand {
    /// Show the launcher (default when no subcommand is given)
    Show {
        /// Target application to show (overrides config)
        #[arg(short, long)]
        target: Option<String>,

        /// Do not launch if the target is already running
        #[arg(long)]
        no_launch: bool,

        /// Do not focus the window if it is already running
        #[arg(long)]
        no_focus: bool,
    },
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

#[derive(Subcommand, Debug)]
enum ConfigCommand {
    /// Print the path of the config file
    Path,
}

#[derive(Subcommand, Debug)]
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
    let show_target = cli.show.target();
    let command = cli.command.unwrap_or(CliCommand::Show {
        target: None,
        no_launch: false,
        no_focus: false,
    });
    if show_target.is_some() && !matches!(command, CliCommand::Show { .. }) {
        eprintln!(
            "summony: show flags can only be used with `summony show` or without a subcommand"
        );
        return ExitCode::FAILURE;
    }
    match exec(command, show_target) {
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

fn exec(command: CliCommand, show_target: Option<ShowTarget>) -> Result<(), AppError> {
    match command {
        CliCommand::Show {
            target,
            no_launch,
            no_focus,
        } => {
            let cmd = if let Some(show_target) = show_target {
                Command::ShowMode {
                    target: show_target,
                }
            } else if let Some(target) = target {
                Command::ShowTarget {
                    target,
                    no_launch,
                    no_focus,
                }
            } else {
                Command::Show
            };
            send(cmd)?;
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

impl ShowOptions {
    fn target(&self) -> Option<ShowTarget> {
        if self.clipboard {
            Some(ShowTarget::Prefix { prefix: ':' })
        } else if self.files {
            Some(ShowTarget::Prefix { prefix: '/' })
        } else if self.calculator {
            Some(ShowTarget::Prefix { prefix: '=' })
        } else if self.command {
            Some(ShowTarget::Prefix { prefix: '!' })
        } else if self.web {
            Some(ShowTarget::Prefix { prefix: '@' })
        } else if self.bluetooth {
            Some(ShowTarget::View {
                name: ShowView::Bluetooth,
            })
        } else if self.wifi {
            Some(ShowTarget::View {
                name: ShowView::Wifi,
            })
        } else if self.media {
            Some(ShowTarget::View {
                name: ShowView::Media,
            })
        } else if self.audio {
            Some(ShowTarget::View {
                name: ShowView::Audio,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_and_explicit_show_preserve_default() {
        let bare = Cli::try_parse_from(["summony"]).unwrap();
        assert!(bare.command.is_none());
        assert_eq!(bare.show.target(), None);

        let explicit = Cli::try_parse_from(["summony", "show"]).unwrap();
        assert!(matches!(explicit.command, Some(CliCommand::Show { .. })));
        assert_eq!(explicit.show.target(), None);
    }

    #[test]
    fn every_prefix_flag_maps_to_its_existing_prefix() {
        for (flag, prefix) in [
            ("--clipboard", ':'),
            ("--files", '/'),
            ("--calculator", '='),
            ("--command", '!'),
            ("--web", '@'),
        ] {
            let cli = Cli::try_parse_from(["summony", "show", flag]).unwrap();
            assert_eq!(
                cli.show.target(),
                Some(ShowTarget::Prefix { prefix }),
                "flag {flag}"
            );
        }
    }

    #[test]
    fn every_view_flag_maps_to_its_named_view() {
        for (flag, name) in [
            ("--bluetooth", ShowView::Bluetooth),
            ("--wifi", ShowView::Wifi),
            ("--media", ShowView::Media),
            ("--audio", ShowView::Audio),
        ] {
            let cli = Cli::try_parse_from(["summony", flag]).unwrap();
            assert_eq!(
                cli.show.target(),
                Some(ShowTarget::View { name }),
                "flag {flag}"
            );
        }
    }

    #[test]
    fn conflicting_show_flags_fail_parsing_before_ipc() {
        let err = Cli::try_parse_from(["summony", "show", "--clipboard", "--wifi"]).unwrap_err();
        assert!(
            err.to_string().contains("cannot be used with") || err.to_string().contains("conflict")
        );
    }
}
