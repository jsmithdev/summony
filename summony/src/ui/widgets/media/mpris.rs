//! MPRIS D-Bus layer (D10): the `org.mpris` root/player proxies, the
//! point-in-time player state read, metadata extraction, and transport
//! controls.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

use tracing::debug;
use zbus::wire::OwnedVariant;

/// Bus-name prefix of all MPRIS players.
const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";

/// MPRIS root object (subset we use).
#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait MprisRoot {
    #[zbus(property)]
    fn identity(&self) -> zbus::Result<String>;
}

/// MPRIS player object (subset we use).
#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait MprisPlayer {
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;
    #[zbus(property)]
    fn can_play(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_pause(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_next(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_previous(&self) -> zbus::Result<bool>;
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
}

/// One visible MPRIS player (D10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PlayerInfo {
    pub(super) bus_name: String,
    pub(super) identity: String,
    pub(super) status: String,
    pub(super) title: String,
    pub(super) artist: String,
    /// Local art path (only `file://` URLs are loaded in v1).
    pub(super) art: Option<String>,
    pub(super) can_play: bool,
    pub(super) can_pause: bool,
    pub(super) can_go_next: bool,
    pub(super) can_go_previous: bool,
}

/// Read the current MPRIS state (D10): every bus name with the MPRIS
/// prefix that answers on its player object.
pub(super) async fn read_state(conn: &zbus::Connection) -> Result<Vec<PlayerInfo>, String> {
    let dbus = zbus::fdo::DBusProxy::new(conn)
        .await
        .map_err(|e| format!("D-Bus unavailable: {e}"))?;
    let names = dbus.list_names().await.map_err(|e| e.to_string())?;
    let mut players = Vec::new();
    for name in names {
        if !name.as_str().starts_with(MPRIS_PREFIX) {
            continue;
        }
        let Some(info) = read_player(conn, name.as_str()).await else {
            debug!(bus_name = %name.as_str(), "media: MPRIS player not responding, skipping");
            continue;
        };
        players.push(info);
    }
    players.sort_by(|a, b| {
        a.identity
            .cmp(&b.identity)
            .then_with(|| a.bus_name.cmp(&b.bus_name))
    });
    Ok(players)
}

/// Read one player's identity + track state (D10). `None` when the
/// player is gone or not answering (e.g. an idle player controller).
async fn read_player(conn: &zbus::Connection, bus_name: &str) -> Option<PlayerInfo> {
    let root = MprisRootProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let player = MprisPlayerProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let identity = root.identity().await.ok()?;
    let identity = if identity.is_empty() {
        bus_name
            .strip_prefix(MPRIS_PREFIX)
            .unwrap_or(bus_name)
            .to_string()
    } else {
        identity
    };
    let status = player.playback_status().await.ok()?;
    let metadata = player.metadata().await.ok()?;
    let (title, artist, art_url) = extract_metadata(&metadata);
    let art = match art_url {
        Some(url) if url.starts_with("https://") => fetch_remote_art(&url).await,
        other => other,
    };
    Some(PlayerInfo {
        bus_name: bus_name.to_string(),
        identity,
        status,
        title,
        artist,
        art,
        can_play: player.can_play().await.unwrap_or(false),
        can_pause: player.can_pause().await.unwrap_or(false),
        can_go_next: player.can_go_next().await.unwrap_or(false),
        can_go_previous: player.can_go_previous().await.unwrap_or(false),
    })
}

/// Pull the display fields out of an MPRIS `Metadata` map (D10).
pub(super) fn extract_metadata(
    meta: &HashMap<String, OwnedVariant>,
) -> (String, String, Option<String>) {
    let title = meta
        .get("xesam:title")
        .and_then(|v| v.downcast_ref::<String>().ok())
        .unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    let art = meta
        .get("mpris:artUrl")
        .and_then(|v| v.downcast_ref::<String>().ok())
        .and_then(|url| {
            if let Some(path) = file_url_to_path(&url) {
                Some(path)
            } else if reqwest::Url::parse(&url).is_ok_and(|parsed| parsed.scheme() == "https") {
                Some(url.to_string())
            } else {
                None
            }
        });
    (title, artist, art)
}

/// Convert a `file://` art URL to a local path (D10). Remote URLs are
/// not loaded in v1.
pub(super) fn file_url_to_path(url: &str) -> Option<String> {
    let raw_path = url.strip_prefix("file://")?;
    if raw_path.is_empty() {
        return None;
    }
    let path = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.to_file_path().ok())
        .unwrap_or_else(|| PathBuf::from(raw_path));
    path.to_str().map(str::to_string)
}

/// Fetch an HTTPS artwork URL into the user's cache. The size limit keeps
/// player-provided metadata from causing an unbounded download.
async fn fetch_remote_art(url: &str) -> Option<String> {
    const MAX_ART_BYTES: usize = 12 * 1024 * 1024;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    let cache_dir = dirs::cache_dir()?.join("summony/media-art");
    let path = cache_dir.join(format!("{:016x}.img", hasher.finish()));
    if path.is_file() {
        return path.to_str().map(str::to_string);
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;

    let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim();
    if !content_type.starts_with("image/") {
        return None;
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_ART_BYTES as u64)
    {
        return None;
    }

    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_ART_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    std::fs::create_dir_all(&cache_dir).ok()?;
    let temporary_path = temporary_art_path(&path);
    std::fs::write(&temporary_path, bytes).ok()?;
    std::fs::rename(&temporary_path, &path).ok()?;
    path.to_str().map(str::to_string)
}

fn temporary_art_path(path: &std::path::Path) -> PathBuf {
    path.with_extension("download")
}

/// A transport control for the selected player (D10).
#[derive(Clone, Copy)]
enum Transport {
    PlayPause,
    Next,
    Previous,
}

/// Call a transport method on the player at `bus_name` (D10).
async fn transport(conn: &zbus::Connection, bus_name: &str, t: Transport) -> Result<(), String> {
    let proxy = MprisPlayerProxy::builder(conn)
        .destination(bus_name)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .map_err(|e| format!("player unavailable: {e}"))?;
    let res = match t {
        Transport::PlayPause => proxy.play_pause().await,
        Transport::Next => proxy.next().await,
        Transport::Previous => proxy.previous().await,
    };
    res.map_err(|e| e.to_string())
}

pub(super) async fn play_pause(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::PlayPause).await
}

pub(super) async fn next_track(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::Next).await
}

pub(super) async fn prev_track(conn: &zbus::Connection, bus_name: &str) -> Result<(), String> {
    transport(conn, bus_name, Transport::Previous).await
}
