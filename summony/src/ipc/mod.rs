//! IPC over a Unix domain socket (B2).
//!
//! Socket at `$XDG_RUNTIME_DIR/summony/summony.sock` (dir 0700, socket
//! 0600). Framing: 4-byte LE length + JSON (see [`protocol`]). The server
//! runs on the daemon's background tokio runtime; commands that touch the
//! GTK window are dispatched to the main loop because GTK is single-threaded.

pub mod client;
pub mod protocol;

use std::os::unix::net::UnixStream as StdUnixStream;
use std::os::unix::prelude::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use tokio::net::{UnixListener, UnixStream};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use protocol::{Command, Response, parse_command, read_frame};

/// Socket directory: `$XDG_RUNTIME_DIR/summony` (mode 0700).
pub fn socket_dir() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("summony")
}

/// Socket path: `$XDG_RUNTIME_DIR/summony/summony.sock` (mode 0600).
pub fn socket_path() -> PathBuf {
    socket_dir().join("summony.sock")
}

/// Remove a stale socket left behind by a crashed daemon (B2).
fn clean_stale_socket(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    match StdUnixStream::connect(path) {
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!("another daemon is already listening on {path:?}"),
        )),
        Err(_) => {
            debug!("removing stale socket {path:?}");
            std::fs::remove_file(path)?;
            Ok(())
        }
    }
}

/// Create the socket directory + listener (0700 dir, 0600 socket).
pub fn bind_listener() -> std::io::Result<UnixListener> {
    let path = socket_path();
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    clean_stale_socket(&path)?;
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Accept loop (B2): one task per connection.
pub async fn serve(listener: UnixListener, cancel: CancellationToken) {
    info!("IPC listening on {}", socket_path().display());
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tokio::spawn(handle_connection(stream));
                }
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    warn!("IPC accept failed: {e}");
                    break;
                }
            },
        }
    }
    debug!("IPC server stopped");
}

/// Handle one client connection: read one frame (EOF = bare connection →
/// show), dispatch it, and write the response.
async fn handle_connection(mut stream: UnixStream) {
    let received = Instant::now();
    let payload = match read_frame(&mut stream).await {
        Ok(p) => p,
        Err(e) => {
            debug!("IPC read failed: {e}");
            return;
        }
    };
    let cmd = match payload {
        // Bare connection (e.g. `nc -U ...`) defaults to show (B2).
        None => Command::Show,
        Some(bytes) => match parse_command(&bytes) {
            Ok(cmd) => cmd,
            Err(e) => {
                write_response(&mut stream, &Response::err(e.to_string())).await;
                return;
            }
        },
    };
    let response = dispatch(cmd, received).await;
    write_response(&mut stream, &response).await;
}

/// Run the command (window commands on the GTK main thread) and return the
/// response.
///
/// GTK objects are not `Send`, so the `invoke` closures below capture only
/// plain data and reach the window through [`crate::ui::with_state`].
async fn dispatch(cmd: Command, received: Instant) -> Response {
    let mut response = match cmd {
        Command::Ping | Command::Status => Response::ok(),
        Command::Stats => {
            let snapshot = crate::sys::snapshot();
            let mut response = Response::ok();
            response.performance = Some(protocol::PerformanceReport {
                warm_show_ms: snapshot.warm_show.map(|d| d.as_millis() as u64),
                idle_rss_kb: snapshot.idle_rss_kb,
                app_index_ms: snapshot.app_index.map(|(d, _)| d.as_millis() as u64),
                app_count: snapshot.app_index.map(|(_, count)| count),
            });
            response
        }
        Command::Show
        | Command::ShowMode { .. }
        | Command::ShowTarget { .. }
        | Command::Hide
        | Command::Close => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            glib::MainContext::default().invoke(move || {
                let resp = crate::ui::with_state(|state| match cmd {
                    Command::Show => state.ui.show(received),
                    Command::ShowMode { target } => state.ui.show_target(received, Some(target)),
                    Command::ShowTarget { .. } => state.ui.show(received),
                    Command::Hide => state.ui.hide(),
                    _ => state.ui.close(),
                })
                .unwrap_or_else(|| Response::err("daemon not ready"));
                let _ = tx.send(resp);
            });
            rx.await
                .unwrap_or_else(|_| Response::err("main loop exited before handling the command"))
        }
        Command::Shutdown => {
            glib::MainContext::default().invoke(crate::ui::quit);
            Response::ok()
        }
    };
    // E1: the daemon reports its version on every response so the client
    // can compare client vs daemon versions.
    response.version = Some(env!("CARGO_PKG_VERSION").to_string());
    response
}

async fn write_response(stream: &mut UnixStream, response: &Response) {
    match protocol::encode(response) {
        Ok(frame) => {
            use tokio::io::AsyncWriteExt;
            match stream.write_all(&frame).await {
                Ok(()) => {
                    if let Err(e) = stream.flush().await {
                        debug!("failed to flush IPC response: {e}");
                    }
                }
                Err(e) => debug!("failed to write IPC response: {e}"),
            }
        }
        Err(e) => warn!("failed to encode IPC response: {e}"),
    }
}
