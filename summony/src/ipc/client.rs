//! Blocking client used by the CLI (B2).
//!
//! Deliberately dependency-light: plain std Unix streams — no tokio, no
//! GTK — so connect + send stays well under the 5 ms budget.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use super::protocol::{self, Command, Response};
use crate::error::AppError;

/// Read/write timeout for a client round-trip.
const TIMEOUT: Duration = Duration::from_secs(2);

/// Connect to the daemon socket, send `cmd`, and wait for the response.
pub fn send_command(socket: &Path, cmd: Command) -> Result<Response, AppError> {
    let mut stream = match UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) => {
            return Err(AppError::ipc(match e.kind() {
                std::io::ErrorKind::NotFound => format!(
                    "no daemon socket at {} — is the daemon running?",
                    socket.display()
                ),
                std::io::ErrorKind::ConnectionRefused => format!(
                    "no daemon listening on {} — the daemon is not running (or crashed)",
                    socket.display()
                ),
                _ => format!("cannot connect to {}: {e}", socket.display()),
            }));
        }
    };
    stream
        .set_read_timeout(Some(TIMEOUT))
        .map_err(AppError::Io)?;
    stream
        .set_write_timeout(Some(TIMEOUT))
        .map_err(AppError::Io)?;
    send_over(&mut stream, cmd)
}

/// Send `cmd` over an already-open stream and read the response (testable).
pub fn send_over(stream: &mut (impl Read + Write), cmd: Command) -> Result<Response, AppError> {
    let frame = protocol::encode(&cmd).map_err(|e| AppError::ipc(format!("encode: {e}")))?;
    stream.write_all(&frame).map_err(AppError::Io)?;
    stream.flush().map_err(AppError::Io)?;
    let payload = protocol::read_frame_blocking(stream)
        .map_err(AppError::Io)?
        .ok_or_else(|| AppError::ipc("daemon closed the connection without responding"))?;
    let resp: Response = serde_json::from_slice(&payload)
        .map_err(|e| AppError::ipc(format!("bad response from daemon: {e}")))?;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn client_round_trip_against_test_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("test.sock");
        let listener = UnixListener::bind(&socket).unwrap();

        let expected = Command::Show;
        let server_expected = expected.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let payload = protocol::read_frame_blocking(&mut stream)
                .unwrap()
                .expect("client sent a frame");
            assert_eq!(protocol::parse_command(&payload).unwrap(), server_expected);
            let frame = protocol::encode(&Response::ok()).unwrap();
            stream.write_all(&frame).unwrap();
        });

        let resp = send_command(&socket, expected).unwrap();
        assert!(resp.ok);
        assert!(resp.error.is_none());
        server.join().unwrap();
    }

    #[test]
    fn client_reports_daemon_down() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("absent.sock");
        let err = send_command(&socket, Command::Ping).unwrap_err();
        assert!(matches!(err, AppError::Ipc(_)));
        assert!(err.to_string().contains("daemon"));
    }
}
