//! The client CLI (B2): the lightweight side of the client–server split.

use std::process::ExitCode;
use std::time::Instant;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};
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
    /// Show apps
    #[arg(long, global = true, conflicts_with_all = ["clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio", "notifications"])]
    apps: bool,
    /// Show clipboard
    #[arg(long, global = true, conflicts_with_all = ["apps", "files", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio", "notifications"])]
    clipboard: bool,
    /// Show files
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio", "notifications"])]
    files: bool,
    /// Show calculator
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "command", "web", "bluetooth", "wifi", "media", "audio", "notifications"])]
    calculator: bool,
    /// Show command runner
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "web", "bluetooth", "wifi", "media", "audio", "notifications"])]
    command: bool,
    /// Show web search
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "bluetooth", "wifi", "media", "audio", "notifications"])]
    web: bool,
    /// Show Bluetooth
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "web", "wifi", "media", "audio", "notifications"])]
    bluetooth: bool,
    /// Show Wi-Fi
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "web", "bluetooth", "media", "audio", "notifications"])]
    wifi: bool,
    /// Show media
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "audio", "notifications"])]
    media: bool,
    /// Show audio
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "media", "notifications"])]
    audio: bool,
    /// Show notifications
    #[arg(long, global = true, conflicts_with_all = ["apps", "clipboard", "files", "calculator", "command", "web", "bluetooth", "wifi", "media", "audio"])]
    notifications: bool,
}

#[derive(Subcommand, Debug)]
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
    let cli = Cli::parse_checked(std::env::args_os()).unwrap_or_else(|e| e.exit());
    let show_target = cli.show.target();
    let command = cli.command.unwrap_or(CliCommand::Show);
    if show_target.is_some() && !matches!(command, CliCommand::Show) {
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
        CliCommand::Show => {
            let cmd = match show_target {
                Some(target) => Command::ShowMode { target },
                None => Command::Show,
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
    match stats.vram_kib {
        Some(kib) => println!(
            "resident VRAM: {:.1} MiB (includes shared allocations)",
            kib as f64 / 1024.0
        ),
        None => println!("resident VRAM: unavailable (older daemon or DRM accounting unavailable)"),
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

impl Cli {
    // clap misses conflicts between flags on opposite sides of `show`.
    fn parse_checked<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cli = Self::try_parse_from(args)?;
        let o = &cli.show;
        let flags = [
            o.apps,
            o.clipboard,
            o.files,
            o.calculator,
            o.command,
            o.web,
            o.bluetooth,
            o.wifi,
            o.media,
            o.audio,
            o.notifications,
        ];
        if flags.into_iter().filter(|set| *set).count() > 1 {
            return Err(Self::command().error(
                ErrorKind::ArgumentConflict,
                "only one show flag can be used at a time",
            ));
        }
        Ok(cli)
    }
}

impl ShowOptions {
    fn target(&self) -> Option<ShowTarget> {
        if self.apps {
            Some(ShowTarget::View {
                name: ShowView::Apps,
            })
        } else if self.clipboard {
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
        } else if self.notifications {
            Some(ShowTarget::View {
                name: ShowView::Notif,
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
        assert!(matches!(explicit.command, Some(CliCommand::Show)));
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
            ("--apps", ShowView::Apps),
            ("--bluetooth", ShowView::Bluetooth),
            ("--wifi", ShowView::Wifi),
            ("--media", ShowView::Media),
            ("--audio", ShowView::Audio),
            ("--notifications", ShowView::Notif),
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
        assert!(Cli::try_parse_from(["summony", "--apps", "--wifi"]).is_err());
        assert!(Cli::try_parse_from(["summony", "--notifications", "--wifi"]).is_err());
        assert!(Cli::parse_checked(["summony", "--clipboard", "show", "--wifi"]).is_err());
    }
}
