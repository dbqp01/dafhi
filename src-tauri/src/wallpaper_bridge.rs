//! Feeds the installed Wallpaper Engine scene with Ciacco's live playback data
//! and lyrics. The scene polls two plain `<script>` files next to itself, which
//! works from `file://` where `fetch` would not.
//!
//! Transport input travels the other way over a loopback-only HTTP listener with
//! a fresh per-launch token, published inside `ciacco-live.js`. Web wallpapers
//! get left clicks on the desktop but no keyboard, so the scene only needs
//! pointer-driven controls.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::http_util::{
    constant_time_eq, drain_body, read_limited_line, read_post_body, HEADER_READ_TIMEOUT,
    MAX_HEADER_COUNT,
};
use crate::models::{LyricsResult, PlaybackState, Track};
use crate::sync::server::SyncControlCommand;
use crate::AppState;

const TARGET_FILE: &str = "wallpaper-target.txt";
const LIVE_FILE: &str = "ciacco-live.js";
const LYRICS_FILE: &str = "ciacco-lyrics.js";
const COVER_FILE: &str = "ciacco-cover.jpg";
const CONTROL_PATH: &str = "/wallpaper";
const MAX_CONTROL_BODY: usize = 4096;

/// Where the scene sends transport commands; published in the live payload.
#[derive(Clone, Serialize)]
struct RemoteControl {
    port: u16,
    token: String,
}

/// Binds an ephemeral loopback port. The token is new every launch, so a stale
/// or leaked file cannot drive playback after a restart.
fn start_remote_control() -> Option<RemoteControl> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    listener.set_nonblocking(true).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = crate::sync::server::generate_sync_token();
    let listener = tokio::net::TcpListener::from_std(listener).ok()?;
    let task_token = token.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let token = task_token.clone();
            tokio::spawn(async move {
                if let Err(error) = handle_control(stream, &token).await {
                    log::debug!("[Wallpaper] control: {error}");
                }
            });
        }
    });
    Some(RemoteControl { port, token })
}

#[derive(serde::Deserialize)]
struct ControlRequest {
    token: String,
    action: String,
    #[serde(rename = "positionMs")]
    position_ms: Option<u64>,
    volume: Option<f32>,
}

/// Only the actions the frontend's sync-control handler already implements.
fn parse_command(body: &[u8], token: &str) -> Result<SyncControlCommand, ()> {
    let request: ControlRequest = serde_json::from_slice(body).map_err(|_| ())?;
    if !constant_time_eq(request.token.as_bytes(), token.as_bytes()) {
        return Err(());
    }
    match request.action.as_str() {
        "toggle" | "play" | "pause" | "next" | "previous" => Ok(SyncControlCommand {
            action: request.action,
            position_ms: None,
            volume: None,
            source_path: None,
        }),
        "seek" => Ok(SyncControlCommand {
            action: request.action,
            position_ms: Some(request.position_ms.ok_or(())?),
            volume: None,
            source_path: None,
        }),
        "volume" => {
            let volume = request.volume.filter(|value| value.is_finite()).ok_or(())?;
            Ok(SyncControlCommand {
                action: request.action,
                position_ms: None,
                volume: Some(crate::audio::sanitize_volume(volume)),
                source_path: None,
            })
        }
        _ => Err(()),
    }
}

fn host_is_loopback(headers: &HashMap<String, String>) -> bool {
    let Some(host) = headers.get("host") else {
        return false;
    };
    let name = host.rsplit_once(':').map(|(name, _)| name).unwrap_or(host);
    name.eq_ignore_ascii_case("127.0.0.1") || name.eq_ignore_ascii_case("localhost")
}

async fn reply(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    status: u16,
    reason: &str,
) -> Result<(), String> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    writer
        .write_all(head.as_bytes())
        .await
        .map_err(|error| error.to_string())
}

async fn handle_control(stream: TcpStream, token: &str) -> Result<(), String> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let request_line = tokio::time::timeout(HEADER_READ_TIMEOUT, read_limited_line(&mut reader))
        .await
        .map_err(|_| "Request header timeout".to_string())??;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    for _ in 0..MAX_HEADER_COUNT {
        let line = tokio::time::timeout(HEADER_READ_TIMEOUT, read_limited_line(&mut reader))
            .await
            .map_err(|_| "Request header timeout".to_string())??;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let body = if method == "POST" {
        match read_post_body(&mut reader, &headers, MAX_CONTROL_BODY).await {
            Ok(body) => body,
            Err((status, _)) => {
                drain_body(&mut reader).await;
                return reply(&mut writer, status, "Bad Request").await;
            }
        }
    } else {
        Vec::new()
    };

    let path = target.split('?').next().unwrap_or_default();
    if !host_is_loopback(&headers) || method != "POST" || path != CONTROL_PATH {
        drain_body(&mut reader).await;
        return reply(&mut writer, 404, "Not Found").await;
    }
    let Ok(command) = parse_command(&body, token) else {
        return reply(&mut writer, 400, "Bad Request").await;
    };
    crate::emit_sync_control(command);
    reply(&mut writer, 204, "No Content").await
}

/// Remembers the folder the user last installed the scene into.
pub fn remember_target(app_data: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::write(
        app_data.join(TARGET_FILE),
        target.to_string_lossy().as_bytes(),
    )
}

pub fn installed_target(app_data: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(app_data.join(TARGET_FILE)).ok()?;
    let target = PathBuf::from(raw.trim().trim_start_matches('\u{feff}'));
    target.is_dir().then_some(target)
}

/// One background task for the whole app session; it sits idle until the scene
/// has been installed once.
pub fn start(app: AppHandle) {
    let Some(app_data) = crate::app_data_dir_cached().cloned() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        // from_std needs the Tokio reactor, so bind inside the runtime.
        let remote = start_remote_control();
        let mut track_key = String::new();
        let mut cover_name = String::new();
        let mut lyrics_key = String::new();
        let mut last_lyrics_try: Option<Instant> = None;
        let mut lyrics_task: Option<tokio::task::JoinHandle<()>> = None;
        let lyrics_written = Arc::new(Mutex::new(String::new()));

        loop {
            let Some(target) = installed_target(&app_data) else {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            };

            let (playback, accent) = {
                let state = app.state::<AppState>();
                let Ok(playback) = state.audio.get_state() else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                let accent = state
                    .settings
                    .lock()
                    .map(|settings| settings.accent_color.clone())
                    .unwrap_or_default();
                (playback, accent)
            };

            let key = playback
                .current_track
                .as_ref()
                .map(|track| format!("{}:{}", track.id, track.path))
                .unwrap_or_default();
            if key != track_key {
                track_key = key.clone();
                lyrics_key.clear();
                last_lyrics_try = None;
                cover_name.clear();
                if let Some(track) = playback.current_track.as_ref() {
                    if let Some(source) = track.artwork_id.as_deref() {
                        if std::fs::copy(source, target.join(COVER_FILE)).is_ok() {
                            cover_name = format!("{COVER_FILE}?v={}", track.id);
                        }
                    }
                }
            }

            let mut live_payload = live_payload(&playback, &accent, &key);
            live_payload["artwork"] = if cover_name.is_empty() {
                Value::Null
            } else {
                Value::String(cover_name.clone())
            };
            live_payload["remote"] = remote
                .as_ref()
                .map(|remote| serde_json::to_value(remote).unwrap_or(Value::Null))
                .unwrap_or(Value::Null);
            let live = script("CIACCO_LIVE", &live_payload);
            if let Err(error) = std::fs::write(target.join(LIVE_FILE), live) {
                log::warn!("[Wallpaper] no se pudo escribir ciacco-live.js: {error}");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }

            if lyrics_task.as_ref().is_some_and(|task| task.is_finished()) {
                lyrics_task = None;
                if let Ok(written) = lyrics_written.lock() {
                    if *written == key {
                        lyrics_key = written.clone();
                    }
                }
            }

            // Lyrics change only with the track, so they get their own file. The
            // fetch runs off the heartbeat: a slow LRCLIB response must not stall
            // ciacco-live.js for longer than the scene's freshness window.
            let retry_due = last_lyrics_try
                .map(|at| at.elapsed() > Duration::from_secs(30))
                .unwrap_or(true);
            if !key.is_empty() && lyrics_key != key && retry_due && lyrics_task.is_none() {
                last_lyrics_try = Some(Instant::now());
                if let Some(track) = playback.current_track.as_ref() {
                    let app = app.clone();
                    let track = track.clone();
                    let target = target.clone();
                    let key = key.clone();
                    let written = Arc::clone(&lyrics_written);
                    lyrics_task = Some(tokio::spawn(async move {
                        if let Some(lyrics) = fetch_lyrics(&app, &track).await {
                            let script = script("CIACCO_LYRICS", &lyrics_payload(&key, &lyrics));
                            match std::fs::write(target.join(LYRICS_FILE), script) {
                                Ok(()) => {
                                    if let Ok(mut written) = written.lock() {
                                        *written = key;
                                    }
                                }
                                Err(error) => {
                                    log::warn!(
                                        "[Wallpaper] no se pudo escribir ciacco-lyrics.js: {error}"
                                    );
                                }
                            }
                        }
                    }));
                }
            }

            let sleep = if playback.is_playing { 1 } else { 3 };
            tokio::time::sleep(Duration::from_secs(sleep)).await;
        }
    });
}

async fn fetch_lyrics(app: &AppHandle, track: &Track) -> Option<LyricsResult> {
    let (integrations, db, allow_online, save_lrc) = {
        let state = app.state::<AppState>();
        let (allow_online, save_lrc) = state
            .settings
            .lock()
            .map(|settings| (settings.download_lyrics_online, settings.save_lyrics_to_lrc))
            .unwrap_or((true, true));
        (
            std::sync::Arc::clone(&state.integrations),
            state.db.clone(),
            allow_online,
            save_lrc,
        )
    };
    match integrations
        .get_lyrics(track, Some(&db), allow_online, save_lrc, false)
        .await
    {
        Ok(lyrics) => Some(lyrics),
        Err(error) => {
            log::warn!("[Wallpaper] letra: {error}");
            None
        }
    }
}

fn live_payload(playback: &PlaybackState, accent: &str, key: &str) -> Value {
    json!({
        "version": 1,
        "updatedAt": now_ms(),
        "trackKey": key,
        "playing": playback.is_playing,
        "paused": playback.is_paused,
        "positionMs": playback.position_ms,
        "durationMs": playback.duration_ms,
        "volume": playback.volume,
        "muted": playback.is_muted,
        "level": playback.level,
        "low": playback.level_low,
        "mid": playback.level_mid,
        "high": playback.level_high,
        "pan": playback.stereo_pan,
        "kick": playback.kick_impulse,
        "accent": accent,
        "track": playback.current_track.as_ref().map(track_payload),
    })
}

fn track_payload(track: &Track) -> Value {
    json!({
        "id": track.id,
        "title": track.title,
        "artists": track.artists,
        "album": track.album_title,
        "albumArtists": track.album_artists,
        "genres": track.genres,
        "year": track.year,
        "trackNumber": track.track_number,
        "trackCount": track.track_count,
        "discNumber": track.disc_number,
        "discCount": track.disc_count,
        "durationMs": track.duration_ms,
        "bitRate": track.bit_rate,
        "sampleRate": track.sample_rate,
        "mimeType": track.mime_type,
        "fileName": track.file_name,
        "hasLyrics": track.has_lyrics,
    })
}

fn lyrics_payload(key: &str, lyrics: &LyricsResult) -> Value {
    json!({
        "trackKey": key,
        "updatedAt": now_ms(),
        "synced": lyrics.is_synced,
        "source": lyrics.source,
        "hasWordTiming": lyrics.has_word_timing,
        "text": lyrics.text,
        "lines": lyrics.lines.iter().map(|line| json!({
            "t": line.time_ms,
            "text": line.text,
            "words": line.words.iter().map(|word| json!({
                "t": word.time_ms,
                "e": word.end_ms,
                "w": word.text,
                "synthetic": word.synthetic,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn script(global: &str, payload: &Value) -> String {
    format!(
        "window.{global} = {};\n",
        serde_json::to_string(payload).unwrap_or_else(|_| "null".into())
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_resolves_the_installed_folder() {
        let root =
            std::env::temp_dir().join(format!("ciacco-wallpaper-bridge-{}", std::process::id()));
        let target = root.join("CiaccoWallpaper");
        std::fs::create_dir_all(&target).unwrap();

        remember_target(&root, &target).unwrap();
        assert_eq!(installed_target(&root), Some(target.clone()));

        std::fs::remove_dir_all(&root).ok();
        assert_eq!(installed_target(&root), None);
    }

    #[test]
    fn idle_payload_has_no_track_and_names_the_global() {
        let payload = live_payload(&PlaybackState::default(), "#ededed", "");
        assert!(payload["track"].is_null());
        assert_eq!(payload["accent"], "#ededed");
        assert_eq!(payload["playing"], false);

        let js = script("CIACCO_LIVE", &payload);
        assert!(js.starts_with("window.CIACCO_LIVE = {"));
        assert!(js.trim_end().ends_with("};"));
    }

    #[test]
    fn control_commands_require_the_token_and_a_known_action() {
        let token = "abc123";
        let seek = parse_command(
            br#"{"token":"abc123","action":"seek","positionMs":42000}"#,
            token,
        )
        .unwrap();
        assert_eq!(seek.action, "seek");
        assert_eq!(seek.position_ms, Some(42000));

        let volume = parse_command(
            br#"{"token":"abc123","action":"volume","volume":0.4}"#,
            token,
        )
        .unwrap();
        assert_eq!(volume.volume, Some(0.4));

        assert!(parse_command(br#"{"token":"nope","action":"toggle"}"#, token).is_err());
        assert!(parse_command(br#"{"token":"abc123","action":"seek"}"#, token).is_err());
        assert!(parse_command(br#"{"token":"abc123","action":"explode"}"#, token).is_err());
    }
}
