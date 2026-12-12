//! Loopback HTTP API for external agents (the `ciacco` CLI and its MCP mode).
//!
//! Desktop only. Binds an ephemeral port on 127.0.0.1 and publishes
//! `{port, token, pid}` to `<appData>/agent.json`. Every request must carry the
//! Bearer token and a loopback `Host` header; without CORS a browser cannot add
//! the Authorization header cross-origin (DNS rebinding is covered by the Host
//! check). Mutations are POST with a JSON body; there is no PATCH/DELETE.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::audio::sanitize_volume;
use crate::audio::AudioEngine;
use crate::db::Database;
use crate::http_util::{
    constant_time_eq, drain_body, read_limited_line, read_post_body, HEADER_READ_TIMEOUT,
    MAX_HEADER_COUNT,
};
use crate::integrations::Integrations;
use crate::jobs::JobManager;
use crate::models::{CustomPlaylist, LocalSyncPlan, Track};
use crate::sync::server::SyncControlCommand;

pub const API_VERSION: u32 = 1;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRACK_PAGE: usize = 500;

#[derive(Clone)]
pub struct AgentApiContext {
    pub token: String,
    pub db: Database,
    pub jobs: Arc<JobManager>,
    pub audio: Arc<AudioEngine>,
    pub integrations: Arc<Integrations>,
    pub app_data_dir: PathBuf,
}

pub fn agent_info_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("agent.json")
}

fn write_agent_info(app_data_dir: &Path, port: u16, token: &str) -> Result<(), String> {
    let path = agent_info_path(app_data_dir);
    let payload = serde_json::json!({
        "port": port,
        "token": token,
        "pid": std::process::id(),
    })
    .to_string();
    let tmp = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // The token is a credential: no other local user may read it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|e| format!("agent.json write failed: {e}"))?;
    use std::io::Write as _;
    file.write_all(payload.as_bytes())
        .map_err(|e| format!("agent.json write failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("agent.json rename failed: {e}"))
}

pub fn remove_agent_info(app_data_dir: &Path) {
    let _ = std::fs::remove_file(agent_info_path(app_data_dir));
}

/// Binds the loopback listener, publishes `agent.json` and serves until the
/// process exits (the task is never cancelled on purpose).
pub async fn start(mut ctx: AgentApiContext) -> Result<(), String> {
    if ctx.token.is_empty() {
        ctx.token = crate::sync::server::generate_sync_token();
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| format!("loopback bind failed: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("loopback addr failed: {e}"))?
        .port();
    write_agent_info(&ctx.app_data_dir, port, &ctx.token)?;
    log::info!("[AgentAPI] listening on 127.0.0.1:{port}");
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                log::warn!("[AgentAPI] accept failed: {err}");
                continue;
            }
        };
        let ctx = ctx.clone();
        tokio::spawn(async move {
            if let Err(err) = handle_connection(stream, ctx).await {
                log::debug!("[AgentAPI] connection ended: {err}");
            }
        });
    }
}

struct ApiError {
    status: u16,
    message: String,
}

impl ApiError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, message)
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, message)
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(500, message)
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self::new(501, message)
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        _ => "Error",
    }
}

async fn send_json<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    status: u16,
    value: &Value,
    head_only: bool,
) -> Result<(), String> {
    let body = serde_json::to_vec(value).map_err(|e| format!("JSON encode failed: {e}"))?;
    let header = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    writer
        .write_all(header.as_bytes())
        .await
        .map_err(|e| format!("Socket write failed: {e}"))?;
    if !head_only {
        writer
            .write_all(&body)
            .await
            .map_err(|e| format!("Socket write failed: {e}"))?;
    }
    writer
        .flush()
        .await
        .map_err(|e| format!("Socket flush failed: {e}"))
}

async fn handle_connection(stream: TcpStream, ctx: AgentApiContext) -> Result<(), String> {
    let (reader_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader_half);

    let req_line = tokio::time::timeout(HEADER_READ_TIMEOUT, read_limited_line(&mut reader))
        .await
        .map_err(|_| "Request header timeout".to_string())??;
    if req_line.is_empty() {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let Some(method) = parts.next().map(str::to_string) else {
        return send_json(
            &mut writer,
            400,
            &json!({"error": "Malformed request line"}),
            false,
        )
        .await;
    };
    let Some(target) = parts.next().map(str::to_string) else {
        return send_json(
            &mut writer,
            400,
            &json!({"error": "Missing request target"}),
            false,
        )
        .await;
    };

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

    if method != "GET" && method != "HEAD" && method != "POST" {
        drain_body(&mut reader).await;
        return send_json(
            &mut writer,
            405,
            &json!({"error": "Only GET, HEAD and POST are supported"}),
            false,
        )
        .await;
    }

    let body = if method == "POST" {
        match read_post_body(&mut reader, &headers, MAX_BODY_BYTES).await {
            Ok(body) => body,
            Err((status, message)) => {
                drain_body(&mut reader).await;
                return send_json(&mut writer, status, &json!({ "error": message }), false).await;
            }
        }
    } else {
        Vec::new()
    };

    if !host_is_loopback(&headers) {
        return send_json(
            &mut writer,
            403,
            &json!({"error": "Host must be loopback (127.0.0.1 or localhost)"}),
            false,
        )
        .await;
    }
    if !bearer_matches(&headers, &ctx.token) {
        return send_json(
            &mut writer,
            401,
            &json!({"error": "Missing or invalid Bearer token"}),
            false,
        )
        .await;
    }

    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    let segments: Result<Vec<String>, String> = path
        .trim_start_matches('/')
        .split('/')
        .map(crate::sync::decode_url_component)
        .collect();
    let Ok(segments) = segments else {
        return send_json(
            &mut writer,
            400,
            &json!({"error": "Invalid URL encoding"}),
            false,
        )
        .await;
    };
    let route: Vec<&str> = segments.iter().map(String::as_str).collect();
    let head_only = method == "HEAD";
    match dispatch(&method, &route, query, body, &ctx).await {
        Ok(value) => send_json(&mut writer, 200, &value, head_only).await,
        Err(err) => {
            send_json(
                &mut writer,
                err.status,
                &json!({ "error": err.message }),
                false,
            )
            .await
        }
    }
}

fn host_is_loopback(headers: &HashMap<String, String>) -> bool {
    let Some(host) = headers.get("host") else {
        return false;
    };
    let host = host.trim();
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    name.eq_ignore_ascii_case("127.0.0.1")
        || name.eq_ignore_ascii_case("localhost")
        || name.eq_ignore_ascii_case("::1")
}

fn bearer_matches(headers: &HashMap<String, String>, token: &str) -> bool {
    headers
        .get("authorization")
        .and_then(|value| {
            let value = value.trim();
            value
                .get(..7)
                .filter(|prefix| prefix.eq_ignore_ascii_case("bearer "))
                .map(|_| value[7..].trim())
        })
        .is_some_and(|provided| constant_time_eq(provided.as_bytes(), token.as_bytes()))
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name == key {
            return crate::sync::decode_url_component(value).ok();
        }
    }
    None
}

fn parse_json<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    if body.is_empty() {
        return Err(ApiError::bad("Missing JSON body"));
    }
    serde_json::from_slice(body).map_err(|err| ApiError::bad(format!("Invalid JSON body: {err}")))
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|err| ApiError::internal(err.to_string()))
}

fn track_by_id(db: &Database, track_id: i64) -> Result<Track, ApiError> {
    db.get_track_by_id(track_id)
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("No track with id {track_id}")))
}

async fn dispatch(
    method: &str,
    route: &[&str],
    query: &str,
    body: Vec<u8>,
    ctx: &AgentApiContext,
) -> Result<Value, ApiError> {
    match (method, route) {
        ("GET" | "HEAD", ["v1", "status"]) => status(ctx),
        ("GET" | "HEAD", ["v1", "library", "tracks"]) => list_tracks(query, ctx),
        ("GET" | "HEAD", ["v1", "library", "tracks", id]) => {
            let track = track_by_id(&ctx.db, parse_id(id)?)?;
            to_value(&track)
        }
        ("GET" | "HEAD", ["v1", "library", "tracks", id, "similar"]) => {
            let limit = query_param(query, "limit")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(20);
            let similar = ctx
                .db
                .find_similar_tracks(parse_id(id)?, limit)
                .map_err(|err| ApiError::internal(err.to_string()))?;
            to_value(&similar)
        }
        ("GET" | "HEAD", ["v1", "library", "playlists"]) => playlists(ctx),
        ("POST", ["v1", "library", "playlists"]) => create_playlist(&body, ctx),
        ("POST", ["v1", "library", "playlists", "update"]) => update_playlist(&body, ctx),
        ("POST", ["v1", "library", "index"]) => index_library(ctx),
        ("GET" | "HEAD", ["v1", "playback"]) => playback(ctx),
        ("POST", ["v1", "playback", action]) => playback_action(action, &body, ctx),
        ("GET" | "HEAD", ["v1", "lyrics", id]) => lyrics_get(parse_id(id)?, query, ctx).await,
        ("POST", ["v1", "lyrics", id]) => lyrics_set(parse_id(id)?, &body, ctx),
        ("POST", ["v1", "lyrics", id, "align"]) => lyrics_align(parse_id(id)?, &body, ctx).await,
        ("GET" | "HEAD", ["v1", "analysis", id]) => analysis_get(parse_id(id)?, ctx),
        ("POST", ["v1", "analysis"]) => analysis_start(&body, ctx),
        ("GET" | "HEAD", ["v1", "jobs", id]) => {
            let job = ctx
                .jobs
                .get(id)
                .ok_or_else(|| ApiError::not_found(format!("No job '{id}'")))?;
            to_value(&job)
        }
        ("POST", ["v1", "jobs", id, "cancel"]) => {
            let job = ctx
                .jobs
                .get(id)
                .ok_or_else(|| ApiError::conflict("Job not found or already finished"))?;
            if job.kind == "index" {
                // The scanner has no cooperative stop yet; do not claim it stopped.
                return Err(ApiError::conflict(
                    "Index jobs cannot be cancelled once started",
                ));
            }
            if ctx.jobs.cancel(id) {
                Ok(json!({ "cancelled": true, "jobId": id }))
            } else {
                Err(ApiError::conflict("Job not found or already finished"))
            }
        }
        ("GET" | "HEAD", ["v1", "compute", "peers"]) => {
            let path = ctx.app_data_dir.join("compute-peers.json");
            match std::fs::read(&path) {
                Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(|err| {
                    ApiError::internal(format!("Invalid compute-peers.json: {err}"))
                }),
                Err(_) => Ok(json!([])),
            }
        }
        ("POST", ["v1", "compute", "pair"]) => Err(ApiError::unavailable(
            "Peer pairing arrives with the remote-compute phase",
        )),
        ("GET" | "HEAD", ["v1", "settings"]) => settings(ctx),
        _ => Err(ApiError::not_found("Unknown endpoint")),
    }
}

fn parse_id(raw: &str) -> Result<i64, ApiError> {
    raw.parse::<i64>()
        .map_err(|_| ApiError::bad(format!("Invalid track id '{raw}'")))
}

fn status(ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let track_count = ctx
        .db
        .count_tracks()
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let playlist_count = ctx
        .db
        .get_playlists()
        .map_err(|err| ApiError::internal(err.to_string()))?
        .len();
    let playback = crate::now_playing_snapshot(&ctx.audio, &crate::sync::discovery::device_name());
    Ok(json!({
        "apiVersion": API_VERSION,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
        "library": { "tracks": track_count, "playlists": playlist_count },
        "playback": playback,
        "jobs": ctx.jobs.list(),
        "capabilities": capabilities(),
    }))
}

fn capabilities() -> Value {
    json!({
        "analysis": true,
        "lyrics": true,
        "localAlign": cfg!(target_os = "windows"),
        "computePair": false,
    })
}

fn list_tracks(query: &str, ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let search = query_param(query, "search").filter(|value| !value.trim().is_empty());
    let limit = query_param(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, MAX_TRACK_PAGE);
    let offset = query_param(query, "offset")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let tracks = ctx
        .db
        .get_tracks(search.as_deref())
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let total = tracks.len();
    let page: Vec<&Track> = tracks.iter().skip(offset).take(limit).collect();
    Ok(json!({ "total": total, "offset": offset, "tracks": page }))
}

fn playlists(ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let scanned = ctx
        .db
        .get_playlists()
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let custom = ctx
        .db
        .get_custom_playlists()
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(json!({ "playlists": scanned, "custom": custom }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePlaylistRequest {
    name: String,
    #[serde(default)]
    track_ids: Vec<i64>,
}

fn resolve_track_paths(db: &Database, ids: &[i64]) -> Result<Vec<String>, ApiError> {
    let mut paths = Vec::with_capacity(ids.len());
    for id in ids {
        paths.push(track_by_id(db, *id)?.path);
    }
    Ok(paths)
}

fn create_playlist(body: &[u8], ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let request: CreatePlaylistRequest = parse_json(body)?;
    let paths = resolve_track_paths(&ctx.db, &request.track_ids)?;
    let playlist = ctx
        .db
        .create_custom_playlist(&request.name, &paths, None)
        .map_err(|err| ApiError::bad(err.to_string()))?;
    to_value(&playlist)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePlaylistRequest {
    name: Option<String>,
    path: Option<String>,
    new_name: Option<String>,
    track_ids: Option<Vec<i64>>,
}

fn update_playlist(body: &[u8], ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let request: UpdatePlaylistRequest = parse_json(body)?;
    let custom = ctx
        .db
        .get_custom_playlists()
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let target: CustomPlaylist = custom
        .into_iter()
        .find(|playlist| {
            request
                .path
                .as_deref()
                .is_some_and(|path| playlist.path == path)
                || request
                    .name
                    .as_deref()
                    .is_some_and(|name| playlist.name == name)
        })
        .ok_or_else(|| ApiError::not_found("Playlist not found"))?;
    if let Some(ids) = request.track_ids.as_deref() {
        let paths = resolve_track_paths(&ctx.db, ids)?;
        ctx.db
            .set_custom_playlist_tracks(&target.path, &paths)
            .map_err(|err| ApiError::bad(err.to_string()))?;
    }
    let updated = if let Some(new_name) = request.new_name.as_deref() {
        ctx.db
            .rename_custom_playlist(&target.path, new_name)
            .map_err(|err| ApiError::bad(err.to_string()))?
    } else {
        ctx.db
            .get_custom_playlists()
            .map_err(|err| ApiError::internal(err.to_string()))?
            .into_iter()
            .find(|playlist| playlist.path == target.path)
            .unwrap_or(target)
    };
    to_value(&updated)
}

fn index_library(ctx: &AgentApiContext) -> Result<Value, ApiError> {
    if ctx
        .jobs
        .list()
        .iter()
        .any(|job| job.kind == "index" && !job.state.is_terminal())
    {
        return Err(ApiError::conflict("An index job is already running"));
    }
    let (job_id, _token) = ctx.jobs.create("index", None, None);
    let jobs = Arc::clone(&ctx.jobs);
    let db = ctx.db.clone();
    let worker = job_id.clone();
    tauri::async_runtime::spawn(async move {
        jobs.start(&worker);
        jobs.progress(&worker, 0.0, "indexando biblioteca");
        let result =
            tokio::task::spawn_blocking(move || crate::db::Indexer::new().index_all_sync(&db))
                .await;
        match result {
            Ok(Ok(count)) => {
                jobs.progress(&worker, 1.0, &format!("{count} pistas actualizadas"));
                jobs.complete(&worker);
            }
            Ok(Err(err)) => {
                jobs.fail(&worker, &err.to_string());
            }
            Err(err) => {
                jobs.fail(&worker, &err.to_string());
            }
        }
    });
    Ok(json!({ "jobId": job_id }))
}

fn playback(ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let snapshot = crate::now_playing_snapshot(&ctx.audio, &crate::sync::discovery::device_name());
    to_value(&snapshot)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PlaybackRequest {
    track_id: Option<i64>,
    path: Option<String>,
    position_ms: Option<u64>,
    volume: Option<f32>,
}

fn playback_action(action: &str, body: &[u8], ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let request: PlaybackRequest = if body.is_empty() {
        PlaybackRequest::default()
    } else {
        parse_json(body)?
    };
    let engine = |result: crate::audio::AudioResult<crate::models::PlaybackState>| {
        result
            .map_err(|err| ApiError::internal(err.to_string()))
            .and_then(|state| to_value(&state))
    };
    match action {
        "play" => {
            let track = match (request.track_id, request.path.as_deref()) {
                (Some(id), _) => track_by_id(&ctx.db, id)?,
                (None, Some(path)) => ctx
                    .db
                    .get_track_by_path(path)
                    .map_err(|err| ApiError::internal(err.to_string()))?
                    .ok_or_else(|| ApiError::not_found("Path is not in the library"))?,
                (None, None) => {
                    return Err(ApiError::bad("Provide trackId or path to play"));
                }
            };
            let state = engine(ctx.audio.play(track))?;
            if let Some(position) = request.position_ms {
                return engine(ctx.audio.seek(position));
            }
            Ok(state)
        }
        "pause" => engine(ctx.audio.pause()),
        "resume" => engine(ctx.audio.resume()),
        "stop" => engine(ctx.audio.stop()),
        "toggle" => {
            let state = ctx
                .audio
                .get_state()
                .map_err(|err| ApiError::internal(err.to_string()))?;
            if state.is_playing && !state.is_paused {
                engine(ctx.audio.pause())
            } else {
                engine(ctx.audio.resume())
            }
        }
        "seek" => {
            let position = request
                .position_ms
                .ok_or_else(|| ApiError::bad("seek needs positionMs"))?;
            engine(ctx.audio.seek(position))
        }
        "volume" => {
            let volume = request
                .volume
                .ok_or_else(|| ApiError::bad("volume needs volume (0..1)"))?;
            let volume = sanitize_volume(volume);
            let state = engine(ctx.audio.set_volume(volume))?;
            if let Ok(mut settings) = ctx.db.load_settings() {
                settings.volume = volume;
                let _ = ctx.db.save_settings(&settings);
            }
            Ok(state)
        }
        "next" | "previous" => {
            crate::emit_sync_control(SyncControlCommand {
                action: action.to_string(),
                position_ms: None,
                volume: None,
                source_path: None,
            });
            Ok(json!({ "accepted": true, "action": action }))
        }
        _ => Err(ApiError::not_found(format!(
            "Unknown playback action '{action}'"
        ))),
    }
}

async fn lyrics_get(track_id: i64, query: &str, ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let track = track_by_id(&ctx.db, track_id)?;
    let online = query_param(query, "online").is_some_and(|value| value == "1" || value == "true");
    let result = ctx
        .integrations
        .get_lyrics(&track, Some(&ctx.db), online, false, false)
        .await
        .map_err(|err| ApiError::not_found(err.to_string()))?;
    to_value(&result)
}

#[derive(Deserialize)]
struct LyricsSetRequest {
    lrc: String,
    #[serde(default)]
    overwrite: bool,
}

fn lyrics_set(track_id: i64, body: &[u8], ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let request: LyricsSetRequest = parse_json(body)?;
    let track = track_by_id(&ctx.db, track_id)?;
    let saved = crate::integrations::lyrics::write_agent_lrc(
        &track,
        &request.lrc,
        request.overwrite,
        Some(&ctx.db),
    )
    .map_err(|reason| match reason.as_str() {
        "invalid_lrc" => ApiError::new(422, "The LRC has no valid [mm:ss] timestamps"),
        "sidecar_exists" => {
            ApiError::conflict("A .lrc sidecar exists; pass overwrite:true to replace it")
        }
        other => ApiError::internal(format!("Could not save lyrics: {other}")),
    })?;
    Ok(json!({ "saved": saved, "trackId": track_id }))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AlignRequest {
    engine: Option<String>,
    text: Option<String>,
}

async fn lyrics_align(
    track_id: i64,
    body: &[u8],
    ctx: &AgentApiContext,
) -> Result<Value, ApiError> {
    let request: AlignRequest = if body.is_empty() {
        AlignRequest::default()
    } else {
        parse_json(body)?
    };
    let engine = request.engine.as_deref().unwrap_or("local");
    if engine != "local" {
        return Err(ApiError::unavailable(
            "Only the local engine is available; remote alignment arrives with the compute-peer phase",
        ));
    }
    if !cfg!(target_os = "windows") {
        return Err(ApiError::unavailable(
            "Local alignment is Windows-only for now",
        ));
    }
    let track = track_by_id(&ctx.db, track_id)?;
    if crate::integrations::lyrics::sidecar_blocks_generated_lrc(&track) {
        return Err(ApiError::conflict(
            "The track has a hand-edited .lrc sidecar; alignment never overwrites it. Replace it with lyrics set --overwrite first",
        ));
    }
    let (text, lines) = match request.text {
        Some(text) => {
            let lines = crate::integrations::lyrics::parse_lrc(&text);
            if lines.is_empty() {
                return Err(ApiError::new(
                    422,
                    "text has no valid [mm:ss] timestamps; send plain text through the peer flow instead",
                ));
            }
            (text, lines)
        }
        None => {
            let current = ctx
                .integrations
                .get_lyrics(&track, Some(&ctx.db), false, false, false)
                .await
                .map_err(|err| ApiError::not_found(err.to_string()))?;
            (current.text, current.lines)
        }
    };
    let (job_id, token) = ctx.jobs.create("align", Some(track.id), None);
    let jobs = Arc::clone(&ctx.jobs);
    let db = ctx.db.clone();
    let worker = job_id.clone();
    tauri::async_runtime::spawn(async move {
        jobs.start(&worker);
        if token.is_cancelled() {
            return;
        }
        jobs.progress(&worker, 0.1, "alineando letra");
        let result =
            crate::align_track_local(&db, track, text, lines, true, LocalSyncPlan::Auto, true)
                .await;
        match result {
            Ok(output) => {
                let message = match &output.saved_lrc_path {
                    Some(_) => "letra guardada junto a la pista",
                    None => "alineación terminada sin sidecar; revisá lyrics get",
                };
                jobs.progress(&worker, 1.0, message);
                jobs.complete(&worker);
            }
            Err(err) => {
                jobs.fail(&worker, &err);
            }
        }
    });
    Ok(json!({ "jobId": job_id }))
}

fn analysis_get(track_id: i64, ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let hash = ctx
        .db
        .get_audio_hash(track_id)
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found("Track has no audio hash yet; run index first"))?;
    let analysis = ctx
        .db
        .get_track_analysis(&hash)
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found("Track has not been analyzed yet"))?;
    to_value(&analysis)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnalyzeRequest {
    track_ids: Option<Vec<i64>>,
    limit: Option<u32>,
    #[serde(default)]
    force: bool,
}

fn analysis_start(body: &[u8], ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let request: AnalyzeRequest = if body.is_empty() {
        AnalyzeRequest {
            track_ids: None,
            limit: None,
            force: false,
        }
    } else {
        parse_json(body)?
    };
    if crate::analysis_job_active(&ctx.jobs) {
        return Err(ApiError::conflict("An analysis job is already running"));
    }
    let tracks = match request.track_ids {
        Some(ids) => {
            let mut tracks = Vec::with_capacity(ids.len());
            for id in ids {
                tracks.push(track_by_id(&ctx.db, id)?);
            }
            tracks
        }
        None => crate::pending_analysis_tracks(&ctx.db, request.limit, request.force),
    };
    let job_id =
        crate::start_analysis_job(ctx.db.clone(), Arc::clone(&ctx.jobs), tracks, request.force);
    Ok(json!({ "jobId": job_id }))
}

fn settings(ctx: &AgentApiContext) -> Result<Value, ApiError> {
    let settings = ctx
        .settings_snapshot()
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "volume": settings,
        "capabilities": capabilities(),
    }))
}

impl AgentApiContext {
    fn settings_snapshot(&self) -> Result<f32, String> {
        // The full AppSettings carries sync tokens; the API only exposes flags.
        let settings = self
            .db
            .load_settings()
            .map_err(|err| format!("Could not read settings: {err}"))?;
        Ok(settings.volume)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct TestServer {
        dir: PathBuf,
        port: u16,
        token: String,
        task: tokio::task::JoinHandle<Result<(), String>>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.task.abort();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    async fn spawn_server() -> TestServer {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("ciacco-agent-api-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Database::open_at(dir.join("data")).unwrap();
        let ctx = AgentApiContext {
            token: String::new(),
            db,
            jobs: Arc::new(JobManager::new()),
            audio: Arc::new(AudioEngine::new()),
            integrations: Arc::new(Integrations::with_app_data_dir(&dir)),
            app_data_dir: dir.clone(),
        };
        let task = tokio::spawn(start(ctx));
        let info_path = agent_info_path(&dir);
        let info = loop {
            if let Ok(bytes) = std::fs::read(&info_path) {
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    break value;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        TestServer {
            dir,
            port: info["port"].as_u64().unwrap() as u16,
            token: info["token"].as_str().unwrap().to_string(),
            task,
        }
    }

    async fn raw_request(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        let mut chunk = [0u8; 4096];
        // Windows may reset after the final write; anything already read is the response.
        while let Ok(read) = stream.read(&mut chunk).await {
            if read == 0 {
                break;
            }
            response.extend_from_slice(&chunk[..read]);
        }
        String::from_utf8_lossy(&response).into_owned()
    }

    fn request(target: &str, host: &str, token: Option<&str>) -> String {
        let auth = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n{auth}Connection: close\r\n\r\n")
    }

    #[tokio::test]
    async fn status_requires_the_token_and_a_loopback_host() {
        let server = spawn_server().await;
        let host = format!("127.0.0.1:{}", server.port);

        let unauthorized = raw_request(server.port, &request("/v1/status", &host, None)).await;
        assert!(unauthorized.starts_with("HTTP/1.1 401"), "{unauthorized}");

        let rebound = raw_request(
            server.port,
            &request("/v1/status", "evil.example", Some(&server.token)),
        )
        .await;
        assert!(rebound.starts_with("HTTP/1.1 403"), "{rebound}");

        let ok = raw_request(
            server.port,
            &request("/v1/status", &host, Some(&server.token)),
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("\"apiVersion\":1"), "{ok}");
    }

    #[tokio::test]
    async fn unknown_endpoints_and_empty_libraries_are_served() {
        let server = spawn_server().await;
        let host = format!("127.0.0.1:{}", server.port);
        let missing = raw_request(
            server.port,
            &request("/v1/nope", &host, Some(&server.token)),
        )
        .await;
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");

        let playlists = raw_request(
            server.port,
            &request("/v1/library/playlists", &host, Some(&server.token)),
        )
        .await;
        assert!(playlists.starts_with("HTTP/1.1 200"), "{playlists}");
        assert!(playlists.contains("\"playlists\":[]"), "{playlists}");
    }

    #[tokio::test]
    async fn agent_json_is_written_atomically_and_names_the_port() {
        let server = spawn_server().await;
        let parsed: Value =
            serde_json::from_slice(&std::fs::read(agent_info_path(&server.dir)).unwrap()).unwrap();
        assert_eq!(parsed["port"].as_u64().unwrap() as u16, server.port);
        assert_eq!(parsed["pid"].as_u64().unwrap() as u32, std::process::id());
        assert!(!parsed["token"].as_str().unwrap().is_empty());
    }
}
