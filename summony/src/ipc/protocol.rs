//! Wire protocol (B2): a 4-byte little-endian length prefix followed by a
//! JSON payload.
//!
//! A connection that closes without sending any payload is a *bare
//! connection* (e.g. `nc -U $XDG_RUNTIME_DIR/summony/summony.sock`) and
//! defaults to `show` — Walker-compatible socket semantics.

use serde::{Deserialize, Serialize};

/// Maximum frame size; guards against malformed length prefixes.
pub const MAX_FRAME_BYTES: u32 = 1024 * 1024;

/// Commands a client can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    Show,
    Hide,
    Close,
    Shutdown,
    /// Liveness + daemon version (E1).
    Status,
    /// Performance budget measurements (E2).
    Stats,
    ShowMode {
        target: ShowTarget,
    },
}

/// A destination to open in a show request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShowTarget {
    /// A Modron query prefix, such as `:` or `/`.
    Prefix { prefix: char },
    /// A named launcher main view.
    View { name: ShowView },
}

/// A main-area view that can be selected directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowView {
    Apps,
    Bluetooth,
    Wifi,
    Media,
    Audio,
    Notif,
}

/// Daemon response to a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The daemon's version (E1); `None` when answered by an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Performance measurements (E2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance: Option<PerformanceReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerformanceReport {
    #[serde(default)]
    pub warm_show_ms: Option<u64>,
    #[serde(default)]
    pub idle_rss_kb: Option<u64>,
    #[serde(default)]
    pub vram_kib: Option<u64>,
    #[serde(default)]
    pub app_index_ms: Option<u64>,
    #[serde(default)]
    pub app_count: Option<usize>,
}

impl Response {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            version: None,
            performance: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            version: None,
            performance: None,
        }
    }
}

/// Errors parsing a frame payload.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("frame too large: {0} bytes (max {MAX_FRAME_BYTES})")]
    FrameTooLarge(u32),
    #[error("malformed payload: {0}")]
    Malformed(String),
    #[error("unknown command: {0}")]
    UnknownCommand(String),
}

/// Frame a serializable value: 4-byte LE length + JSON bytes.
pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, serde_json::Error> {
    let payload = serde_json::to_vec(msg)?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

#[derive(Deserialize)]
struct Envelope {
    cmd: String,
}

/// Parse a command from a frame payload.
///
/// An empty payload is a bare connection and defaults to [`Command::Show`].
pub fn parse_command(payload: &[u8]) -> Result<Command, ProtocolError> {
    if payload.is_empty() {
        return Ok(Command::Show);
    }
    let env: Envelope =
        serde_json::from_slice(payload).map_err(|e| ProtocolError::Malformed(e.to_string()))?;
    match env.cmd.as_str() {
        "ping" => Ok(Command::Ping),
        "show" => Ok(Command::Show),
        "hide" => Ok(Command::Hide),
        "close" => Ok(Command::Close),
        "shutdown" => Ok(Command::Shutdown),
        "status" => Ok(Command::Status),
        "stats" => Ok(Command::Stats),
        "show_mode" => serde_json::from_slice::<Command>(payload)
            .map_err(|e| ProtocolError::Malformed(e.to_string())),
        other => Err(ProtocolError::UnknownCommand(other.to_string())),
    }
}

/// Read one frame from an async stream (server side).
///
/// Returns `Ok(None)` on a clean EOF before any payload — the
/// bare-connection case.
pub async fn read_frame<R>(reader: &mut R) -> std::io::Result<Option<Vec<u8>>>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut len_buf = [0u8; 4];
    let len = match tokio::io::AsyncReadExt::read_exact(reader, &mut len_buf).await {
        Ok(_) => u32::from_le_bytes(len_buf),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    };
    if len > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            ProtocolError::FrameTooLarge(len),
        ));
    }
    let mut buf = vec![0u8; len as usize];
    tokio::io::AsyncReadExt::read_exact(reader, &mut buf).await?;
    Ok(Some(buf))
}

/// Read one frame from a blocking reader (client side).
pub fn read_frame_blocking<R: std::io::Read>(reader: &mut R) -> std::io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    let len = match std::io::Read::read_exact(reader, &mut len_buf) {
        Ok(()) => u32::from_le_bytes(len_buf),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    };
    if len > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            ProtocolError::FrameTooLarge(len),
        ));
    }
    let mut buf = vec![0u8; len as usize];
    std::io::Read::read_exact(reader, &mut buf)?;
    Ok(Some(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn older_performance_report_has_no_vram() {
        let report: PerformanceReport = serde_json::from_str(
            r#"{"warm_show_ms":1,"idle_rss_kb":1024,"app_index_ms":2,"app_count":3}"#,
        )
        .unwrap();
        assert_eq!(report.vram_kib, None);
    }

    #[test]
    fn encode_decode_round_trip() {
        for cmd in [
            Command::Ping,
            Command::Show,
            Command::Hide,
            Command::Close,
            Command::Shutdown,
            Command::Status,
            Command::Stats,
        ] {
            let frame = encode(&cmd).unwrap();
            let len = u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize;
            assert_eq!(len, frame.len() - 4);
            assert_eq!(parse_command(&frame[4..]).unwrap(), cmd);
        }
    }

    #[test]
    fn bare_payload_defaults_to_show() {
        assert_eq!(parse_command(b"").unwrap(), Command::Show);
    }

    #[test]
    fn unknown_command_rejected() {
        let err = parse_command(br#"{"cmd":"teleport"}"#).unwrap_err();
        assert!(
            matches!(err, ProtocolError::UnknownCommand(ref c) if c == "teleport"),
            "got {err:?}"
        );
    }

    #[test]
    fn malformed_payload_rejected() {
        assert!(matches!(
            parse_command(b"not json").unwrap_err(),
            ProtocolError::Malformed(_)
        ));
        assert!(matches!(
            parse_command(b"[1,2,3]").unwrap_err(),
            ProtocolError::Malformed(_)
        ));
        // Valid JSON but no `cmd` field.
        assert!(matches!(
            parse_command(b"{}").unwrap_err(),
            ProtocolError::Malformed(_)
        ));
    }

    #[test]
    fn blocking_frame_reader_handles_eof_and_frames() {
        let frame = encode(&Command::Ping).unwrap();
        let mut cursor = Cursor::new(frame);
        let payload = read_frame_blocking(&mut cursor).unwrap().unwrap();
        assert_eq!(parse_command(&payload).unwrap(), Command::Ping);

        // Clean EOF with no data → None (bare connection).
        let mut empty = Cursor::new(Vec::<u8>::new());
        assert!(read_frame_blocking(&mut empty).unwrap().is_none());
    }

    #[test]
    fn blocking_frame_reader_rejects_huge_length() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut cursor = Cursor::new(buf);
        let err = read_frame_blocking(&mut cursor).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn async_frame_reader_handles_eof_and_frames() {
        let mut empty = Cursor::new(Vec::<u8>::new());
        assert!(read_frame(&mut empty).await.unwrap().is_none());

        let frame = encode(&Command::Hide).unwrap();
        let mut cursor = Cursor::new(frame);
        let payload = read_frame(&mut cursor).await.unwrap().unwrap();
        assert_eq!(parse_command(&payload).unwrap(), Command::Hide);
    }

    #[test]
    fn show_mode_target_round_trips() {
        let target = ShowTarget::Prefix { prefix: ':' };
        let cmd = Command::ShowMode { target };
        let frame = encode(&cmd).unwrap();
        assert_eq!(parse_command(&frame[4..]).unwrap(), cmd);

        let target = ShowTarget::View {
            name: ShowView::Bluetooth,
        };
        let cmd = Command::ShowMode { target };
        let frame = encode(&cmd).unwrap();
        assert_eq!(parse_command(&frame[4..]).unwrap(), cmd);
    }

    #[test]
    fn show_mode_rejects_unknown_target_view() {
        let err =
            parse_command(br#"{"cmd":"show_mode","target":{"kind":"view","name":"calendar"}}"#)
                .unwrap_err();
        assert!(matches!(err, ProtocolError::Malformed(_)));
    }
}
