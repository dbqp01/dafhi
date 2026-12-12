//! LAN Sync client: pairs with PC server, diffs mirror root, downloads with
//! resumable HTTP Range, confines deletes inside mirror root, rewrites `.m3u8`
//! playlists, triggers incremental indexing, and applies stats atomically.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{AUTHORIZATION, RANGE};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use walkdir::WalkDir;

use crate::db::indexer::is_supported_audio_file;
pub(crate) use crate::db::schema::canonicalize_clean;
use crate::db::schema::is_path_under_folder;
use crate::db::{default_music_dir, Database, Indexer};
use crate::integrations::encode_url_segment;
use crate::integrations::lyrics::MAX_LRC_BYTES;
use crate::models::{SyncNowPlaying, SyncProfile, SyncProgress, SyncResult, SyncTrackStats};
use crate::sync::manifest::{
    compute_full_sha256, compute_partial_sha256, SyncLyricsEntry, SyncManifest, SyncPlaylistEntry,
    SyncTrackEntry,
};
use crate::sync::{
    decode_url_component, emit_sync_progress, is_safe_rel_path, SYNC_PROTOCOL_VERSION,
};

const SYNC_INDEX_FILE: &str = ".ciacco-sync-index.json";
const LEGACY_SYNC_INDEX_FILE: &str = ".dafhi-sync-index.json";
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct LocalSyncIndex {
    entries: HashMap<String, CachedMirrorFile>,
    #[serde(default)]
    lyrics: HashMap<String, CachedLyricsFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMirrorFile {
    profile: SyncProfile,
    source_sha256_partial: String,
    local_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedLyricsFile {
    sha256: String,
    local_size: u64,
}

/// Parses `ciacco-sync://host:port?token=...`, `dafhi-sync://host:port?token=...`,
/// `http(s)://host:port?token=...`, or `host:port[?token=...]` together with an optional explicit token override.
pub fn parse_pairing_input(
    pairing_url: &str,
    token_override: Option<&str>,
) -> Result<(String, String), String> {
    let trimmed = pairing_url.trim();
    if trimmed.is_empty() {
        return Err("Pairing URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Pairing URL contains invalid whitespace or control characters".to_string());
    }

    let (scheme, rest) = if let Some(after) = trimmed.strip_prefix("ciacco-sync://") {
        ("http", after)
    } else if let Some(after) = trimmed.strip_prefix("dafhi-sync://") {
        ("http", after)
    } else if let Some(after) = trimmed.strip_prefix("http://") {
        ("http", after)
    } else if let Some(after) = trimmed.strip_prefix("https://") {
        ("https", after)
    } else if trimmed.contains("://") {
        return Err("Unsupported pairing URL scheme".to_string());
    } else {
        ("http", trimmed)
    };

    let (authority_and_path, query) = match rest.split_once('?') {
        Some((left, q)) => (left, q),
        None => (rest, ""),
    };

    let authority = authority_and_path.trim_end_matches('/');
    if authority.is_empty() || authority.contains('/') {
        return Err(format!("Invalid host/port in pairing URL: {trimmed}"));
    }

    let query_version = query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == "v").then_some(v)
    });
    if let Some(raw_version) = query_version {
        let version: u32 = raw_version
            .trim()
            .parse()
            .map_err(|_| "Invalid LAN sync protocol version in pairing URL".to_string())?;
        if version < SYNC_PROTOCOL_VERSION {
            return Err(format!(
                "The PC uses an older Ciacco (LAN sync protocol v{version}); update it to v{SYNC_PROTOCOL_VERSION} or newer"
            ));
        }
    }

    let query_token = query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == "token")
            .then(|| decode_url_component(v))
            .transpose()
            .ok()
            .flatten()
    });

    let token = token_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| query_token.filter(|s| !s.trim().is_empty()))
        .ok_or_else(|| "Missing pairing token".to_string())?;

    Ok((format!("{scheme}://{authority}"), token))
}

/// Polls the paired PC's live playback for the ecosystem indicator. Returns
/// `None` when there is no saved pairing or the PC is unreachable; presence is
/// best-effort and never surfaces an error to the UI.
pub async fn fetch_remote_now_playing(db: &Database) -> Option<SyncNowPlaying> {
    let pairing = crate::sync::pairing_store::load_pairing(db)
        .ok()
        .flatten()?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(1200))
        .timeout(Duration::from_millis(2500))
        .build()
        .ok()?;
    for base in pairing_bases(&pairing) {
        let Ok(resp) = client
            .get(format!("{}/now-playing", base.trim_end_matches('/')))
            .header(AUTHORIZATION, format!("Bearer {}", pairing.token))
            .header("x-ciacco-sync-version", SYNC_PROTOCOL_VERSION.to_string())
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(body) = resp.bytes().await else {
            continue;
        };
        if let Ok(now_playing) = serde_json::from_slice::<SyncNowPlaying>(&body) {
            return Some(now_playing);
        }
    }
    None
}

/// LAN endpoint first, then the public one learned from the PC.
fn pairing_bases(pairing: &crate::sync::pairing_store::SyncPairing) -> Vec<String> {
    let mut bases = vec![pairing.url.clone()];
    if let Some(remote) = pairing
        .remote_url
        .as_deref()
        .map(str::trim)
        .filter(|remote| !remote.is_empty() && *remote != pairing.url)
    {
        bases.push(remote.to_string());
    }
    bases
}

/// Sends an authenticated transport command to the paired PC, falling back to
/// the public endpoint when the LAN one is unreachable (e.g. outside home).
pub async fn send_remote_control(
    db: &Database,
    action: &str,
    position_ms: Option<u64>,
    volume: Option<f32>,
    serve_rel_path: Option<&str>,
) -> Result<(), String> {
    let pairing = crate::sync::pairing_store::load_pairing(db)?
        .ok_or_else(|| "No hay un PC emparejado".to_string())?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("Failed creating control client: {e}"))?;
    let body = serde_json::to_vec(&serde_json::json!({
        "action": action,
        "positionMs": position_ms,
        "volume": volume,
        "serveRelPath": serve_rel_path,
    }))
    .map_err(|e| format!("Failed building control payload: {e}"))?;

    let mut last_error = "No se pudo contactar al PC".to_string();
    for base in pairing_bases(&pairing) {
        match client
            .post(format!("{}/control", base.trim_end_matches('/')))
            .header(AUTHORIZATION, format!("Bearer {}", pairing.token))
            .header("x-ciacco-sync-version", SYNC_PROTOCOL_VERSION.to_string())
            .header("content-type", "application/json")
            .body(body.clone())
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => return Ok(()),
            Ok(resp) => {
                last_error = format!("El PC respondió HTTP {} al control remoto", resp.status())
            }
            Err(err) => last_error = format!("No se pudo contactar al PC: {err}"),
        }
    }
    Err(last_error)
}

/// Plays one track of the local mirror on the paired PC. The server resolves the
/// mirror-relative path against its own manifest before touching anything.
pub async fn play_track_on_remote(db: &Database, track_path: &str) -> Result<(), String> {
    let mirror_root = resolve_mirror_root(db, None)?;
    let track = canonicalize_clean(Path::new(track_path))
        .map_err(|e| format!("Failed resolving track path: {e}"))?;
    let rel = track
        .strip_prefix(&mirror_root)
        .map_err(|_| "La canción no está dentro de la carpeta de sincronización".to_string())?;
    let rel = rel
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    if !is_safe_rel_path(&rel) {
        return Err("Ruta de sincronización inválida".to_string());
    }
    send_remote_control(db, "play-track", None, None, Some(&rel)).await
}

/// Resolves the mirror directory (`<Music>/Ciacco/Sync` by default or explicit `target_dir`).
pub fn resolve_mirror_root(db: &Database, target_dir: Option<&str>) -> Result<PathBuf, String> {
    let raw = if let Some(dir) = target_dir.map(str::trim).filter(|s| !s.is_empty()) {
        PathBuf::from(dir)
    } else if cfg!(target_os = "android") {
        // Scoped storage keeps /storage/emulated/0/Music read-only for the app,
        // so the Android mirror lives in app-private storage.
        db.app_data_dir().join("Sync")
    } else if let Some(music) = default_music_dir() {
        music.join("Ciacco").join("Sync")
    } else {
        db.app_data_dir().join("Sync")
    };

    fs::create_dir_all(&raw)
        .map_err(|e| format!("Failed creating sync mirror folder {}: {e}", raw.display()))?;
    canonicalize_clean(&raw)
        .map_err(|e| format!("Failed resolving sync mirror folder {}: {e}", raw.display()))
}

/// Confines a manifest relative path strictly inside `mirror_root_canon`, rejecting
/// traversal segments and any intermediate symlinks pointing outside `mirror_root_canon`.
pub fn resolve_confined_mirror_path(
    mirror_root_canon: &Path,
    rel: &str,
) -> Result<PathBuf, String> {
    if !is_safe_rel_path(rel) {
        return Err(format!("Unsafe relative path rejected: {rel}"));
    }
    let mut cur = mirror_root_canon.to_path_buf();
    for seg in rel.split('/') {
        cur.push(seg);
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                let target_canon = canonicalize_clean(&cur).map_err(|e| {
                    format!(
                        "Failed resolving symlink inside mirror {}: {e}",
                        cur.display()
                    )
                })?;
                if !target_canon.starts_with(mirror_root_canon) {
                    return Err(format!(
                        "Refusing symlink escaping mirror root: {}",
                        cur.display()
                    ));
                }
            }
        }
    }
    Ok(cur)
}

/// Deletes `candidate` only if its canonical path resides strictly inside `mirror_root_canon`.
pub fn delete_confined_file(mirror_root_canon: &Path, candidate: &Path) -> Result<bool, String> {
    if !candidate.exists() && fs::symlink_metadata(candidate).is_err() {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(candidate)
        .map_err(|e| format!("Failed stating {}: {e}", candidate.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "Refusing to delete symlink inside mirror: {}",
            candidate.display()
        ));
    }
    let canon = canonicalize_clean(candidate)
        .map_err(|e| format!("Failed canonicalizing {}: {e}", candidate.display()))?;
    if canon == mirror_root_canon || !canon.starts_with(mirror_root_canon) {
        return Err(format!(
            "Refusing to delete path outside mirror root: {}",
            candidate.display()
        ));
    }
    fs::remove_file(&canon).map_err(|e| {
        format!(
            "Failed deleting removed mirror track {}: {e}",
            canon.display()
        )
    })?;
    Ok(true)
}

/// Deletes audio files under `mirror_root_canon` that are not in `expected_paths`,
/// refusing any file outside `mirror_root_canon`.
pub fn prune_removed_mirror_tracks(
    mirror_root_canon: &Path,
    expected_paths: &HashSet<PathBuf>,
) -> Result<usize, String> {
    let mut candidates = Vec::new();
    for entry in WalkDir::new(mirror_root_canon)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_supported_audio_file(path) {
            continue;
        }
        if !expected_paths.contains(path) {
            candidates.push(path.to_path_buf());
        }
    }

    let mut deleted = 0usize;
    for candidate in candidates {
        if delete_confined_file(mirror_root_canon, &candidate)? {
            deleted += 1;
        }
    }

    prune_empty_subdirs(mirror_root_canon);
    Ok(deleted)
}

fn prune_empty_subdirs(mirror_root_canon: &Path) {
    let mut dirs: Vec<PathBuf> = WalkDir::new(mirror_root_canon)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_dir() && e.path() != mirror_root_canon)
        .map(|e| e.path().to_path_buf())
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in dirs {
        if let Ok(mut rd) = fs::read_dir(&dir) {
            if rd.next().is_none() {
                let _ = fs::remove_dir(&dir);
            }
        }
    }
}

/// Rewrites `.m3u8` manifests into `playlists_dest_dir` pointing to local files under
/// `mirror_root_canon`, preserving `#EXTM3U`, comments, and `#EXTINF` lines.
pub fn apply_synced_playlists(
    playlists: &[SyncPlaylistEntry],
    playlists_dest_dir: &Path,
    mirror_root_canon: &Path,
) -> Result<usize, String> {
    if playlists.is_empty() {
        return Ok(0);
    }
    fs::create_dir_all(playlists_dest_dir).map_err(|e| {
        format!(
            "Failed creating playlists dir {}: {e}",
            playlists_dest_dir.display()
        )
    })?;

    let mut applied = 0usize;
    for entry in playlists {
        let safe_name = sanitize_playlist_filename(&entry.file_name, &entry.name);
        let dest = playlists_dest_dir.join(&safe_name);
        let mut out_lines = Vec::new();
        let mut pending_extinf: Vec<String> = Vec::new();

        for raw_line in entry.content.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() {
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                if comment.to_ascii_uppercase().starts_with("EXTINF") {
                    pending_extinf.push(line.to_string());
                } else {
                    out_lines.push(line.to_string());
                }
                continue;
            }

            match resolve_confined_mirror_path(mirror_root_canon, line) {
                Ok(local_path) => {
                    out_lines.append(&mut pending_extinf);
                    out_lines.push(local_path.to_string_lossy().into_owned());
                }
                Err(err) => {
                    log::warn!("[SyncClient] Skipping unsafe playlist entry '{line}': {err}");
                    pending_extinf.clear();
                }
            }
        }

        let mut content = out_lines.join("\n");
        content.push('\n');

        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = playlists_dest_dir.join(format!("{safe_name}.{seq}.tmp"));
        fs::write(&tmp, content.as_bytes())
            .map_err(|e| format!("Failed writing temp playlist {}: {e}", tmp.display()))?;
        if let Err(err) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "Failed finalizing playlist {}: {err}",
                dest.display()
            ));
        }
        applied += 1;
    }

    Ok(applied)
}

fn sanitize_playlist_filename(file_name: &str, fallback_name: &str) -> String {
    let raw = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_name);
    let mut clean: String = raw
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '-'
            } else {
                ch
            }
        })
        .collect();
    while clean.ends_with('.') || clean.ends_with(' ') {
        clean.pop();
    }
    if clean.is_empty() || clean == "." || clean == ".." {
        clean = "Synced Playlist".to_string();
    }
    format!("{clean}.m3u8")
}

/// Runs a full LAN sync from `pairing_url` into `target_dir` (or `<Music>/Ciacco/Sync`),
/// emitting `"sync-progress"` events to `app` when provided.
pub async fn run_lan_sync_client(
    db: Database,
    indexer: &Indexer,
    app: Option<AppHandle>,
    pairing_url: String,
    token: Option<String>,
    target_dir: Option<String>,
    cancel_flag: Arc<AtomicBool>,
) -> Result<SyncResult, String> {
    // Saved before the transfer starts (not only on success) so an interrupted
    // first sync can resume on the next launch.
    if let Err(err) = crate::sync::pairing_store::begin_sync(&db, &pairing_url, token.as_deref()) {
        log::warn!("[SyncClient] Could not persist pairing before sync: {err}");
    }

    let result = run_lan_sync_client_inner(
        &db,
        indexer,
        app.as_ref(),
        &pairing_url,
        token.as_deref(),
        target_dir.as_deref(),
        &cancel_flag,
    )
    .await;

    // Failed runs keep pending_sync so the next launch retries in the background.
    // shortcut: a rejected token also retries each launch; forgetting the pairing stops it.
    if result.is_ok() || cancel_flag.load(Ordering::SeqCst) {
        if let Err(err) = crate::sync::pairing_store::finish_sync(&db) {
            log::warn!("[SyncClient] Could not clear pending sync: {err}");
        }
    }

    if let Err(ref err) = result {
        if cancel_flag.load(Ordering::SeqCst) {
            emit_sync_progress(
                app.as_ref(),
                &SyncProgress {
                    running: false,
                    stage: "cancelled".to_string(),
                    completed_files: 0,
                    total_files: 0,
                    bytes_transferred: 0,
                    bytes_per_sec: 0.0,
                    current_file: None,
                    error: Some(err.clone()),
                },
            );
        } else {
            emit_sync_progress(
                app.as_ref(),
                &SyncProgress {
                    running: false,
                    stage: "error".to_string(),
                    completed_files: 0,
                    total_files: 0,
                    bytes_transferred: 0,
                    bytes_per_sec: 0.0,
                    current_file: None,
                    error: Some(err.clone()),
                },
            );
        }
    }

    result
}

async fn run_lan_sync_client_inner(
    db: &Database,
    indexer: &Indexer,
    app: Option<&AppHandle>,
    pairing_url: &str,
    token_override: Option<&str>,
    target_dir: Option<&str>,
    cancel_flag: &AtomicBool,
) -> Result<SyncResult, String> {
    check_cancelled(cancel_flag)?;
    let (mut base_url, token) = parse_pairing_input(pairing_url, token_override)?;
    let mirror_root = resolve_mirror_root(db, target_dir)?;

    emit_sync_progress(
        app,
        &SyncProgress {
            running: true,
            stage: "connecting".to_string(),
            ..Default::default()
        },
    );

    let mut default_headers = reqwest::header::HeaderMap::new();
    default_headers.insert(
        reqwest::header::HeaderName::from_static("x-ciacco-sync-version"),
        reqwest::header::HeaderValue::from_str(&SYNC_PROTOCOL_VERSION.to_string())
            .map_err(|e| format!("Failed building sync client headers: {e}"))?,
    );
    let client = reqwest::Client::builder()
        .default_headers(default_headers)
        .connect_timeout(Duration::from_secs(10))
        // Bounds every body read: without it a lost Wi-Fi link leaves the sync
        // future pending forever and the cancel flag is never observed.
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    // The phone's explicit sync request: the PC rebuilds its snapshot with
    // current stats/lyrics and answers with the WAN endpoint, if it has one.
    // Best-effort: older PCs without the route still serve /manifest normally.
    if let Ok(ack) = client
        .post(format!("{base_url}/sync-request"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
    {
        if ack.status().is_success() {
            if let Ok(bytes) = ack.bytes().await {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if let Some(wan_url) = value.get("wanUrl").and_then(|v| v.as_str()) {
                        if let Err(err) = crate::sync::pairing_store::learn_remote_url(db, wan_url)
                        {
                            log::warn!(
                                "[SyncClient] Could not remember the PC's WAN endpoint: {err}"
                            );
                        }
                    }
                }
            }
        }
    }

    check_cancelled(cancel_flag)?;
    let manifest_url = format!("{base_url}/manifest");
    let mut resp = match client
        .get(&manifest_url)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            // Outside the LAN: retry the same request on the public endpoint the
            // PC advertised during an earlier sync.
            let fallback = crate::sync::pairing_store::load_pairing(db)
                .ok()
                .flatten()
                .and_then(|pairing| pairing.remote_url)
                .filter(|remote| *remote != base_url);
            match fallback {
                Some(remote) => {
                    base_url = remote;
                    client
                        .get(format!("{base_url}/manifest"))
                        .header(AUTHORIZATION, format!("Bearer {token}"))
                        .send()
                        .await
                        .map_err(|e| format!("Failed connecting to sync server {base_url}: {e}"))?
                }
                None => {
                    return Err(format!(
                        "Failed connecting to sync server {manifest_url}: {err}"
                    ))
                }
            }
        }
    };

    if !resp.status().is_success() {
        return Err(format!(
            "Sync server returned HTTP {} for /manifest",
            resp.status()
        ));
    }

    if resp
        .content_length()
        .is_some_and(|len| len > MAX_MANIFEST_BYTES as u64)
    {
        return Err(format!(
            "Sync manifest exceeds {MAX_MANIFEST_BYTES} bytes; refusing to download it"
        ));
    }
    let mut manifest_bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading sync manifest response: {e}"))?
    {
        if manifest_bytes.len() + chunk.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "Sync manifest exceeds {MAX_MANIFEST_BYTES} bytes; refusing to download it"
            ));
        }
        manifest_bytes.extend_from_slice(&chunk);
    }
    let manifest: SyncManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Failed decoding sync manifest: {e}"))?;
    if manifest.version < SYNC_PROTOCOL_VERSION {
        return Err(format!(
            "The PC uses an older Ciacco (LAN sync protocol v{}); update it to v{SYNC_PROTOCOL_VERSION} or newer",
            manifest.version
        ));
    }

    // An empty manifest (fresh/corrupt PC library, all folders hidden) would
    // prune the whole mirror. Refuse instead of destroying local music.
    let local_index = load_local_sync_index(&mirror_root);
    if manifest.tracks.is_empty()
        && !(local_index.entries.is_empty() && local_index.lyrics.is_empty())
    {
        return Err(
            "El PC envió un manifiesto vacío; se conserva la música ya sincronizada".to_string(),
        );
    }

    check_cancelled(cancel_flag)?;

    emit_sync_progress(
        app,
        &SyncProgress {
            running: true,
            stage: "comparing".to_string(),
            total_files: manifest.tracks.len(),
            ..Default::default()
        },
    );

    let mut index_guard = SyncIndexGuard {
        mirror_root: &mirror_root,
        index: local_index,
        dirty: false,
    };
    let mut expected_paths: HashSet<PathBuf> = HashSet::with_capacity(manifest.tracks.len());
    let mut to_download: Vec<(SyncTrackEntry, PathBuf)> = Vec::new();
    let mut skipped = 0usize;

    for entry in &manifest.tracks {
        check_cancelled(cancel_flag)?;
        let dest = resolve_confined_mirror_path(&mirror_root, &entry.serve_rel_path)?;
        expected_paths.insert(dest.clone());

        if is_mirror_track_up_to_date(&dest, entry, manifest.profile, &index_guard.index) {
            skipped += 1;
        } else {
            to_download.push((entry.clone(), dest));
        }
    }

    // Lyrics sidecars travel next to their mirrored audio. They are small and
    // independent: every failure is non-fatal for the rest of the sync.
    let audio_serve_paths: HashSet<&str> = manifest
        .tracks
        .iter()
        .map(|track| track.serve_rel_path.as_str())
        .collect();
    let mut lyrics_to_download: Vec<(SyncLyricsEntry, PathBuf)> = Vec::new();
    for entry in &manifest.lyrics {
        check_cancelled(cancel_flag)?;
        if audio_serve_paths.contains(entry.serve_rel_path.as_str()) {
            log::warn!(
                "[SyncClient] Skipping lyrics path that collides with audio: {}",
                entry.serve_rel_path
            );
            continue;
        }
        let dest = match resolve_confined_mirror_path(&mirror_root, &entry.serve_rel_path) {
            Ok(dest) => dest,
            Err(err) => {
                log::warn!(
                    "[SyncClient] Skipping unsafe lyrics path {}: {err}",
                    entry.serve_rel_path
                );
                continue;
            }
        };
        if is_mirror_lyrics_up_to_date(&dest, entry) {
            continue;
        }
        lyrics_to_download.push((entry.clone(), dest));
    }

    let total_files = to_download.len() + lyrics_to_download.len();
    let mut copied = 0usize;
    let mut bytes_transferred: u64 = 0;
    let transfer_start = Instant::now();
    let mut last_emit = Instant::now() - PROGRESS_EMIT_INTERVAL;

    for (idx, (entry, dest)) in to_download.iter().enumerate() {
        check_cancelled(cancel_flag)?;

        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            last_emit = Instant::now();
            emit_sync_progress(
                app,
                &SyncProgress {
                    running: true,
                    stage: "copying".to_string(),
                    completed_files: idx,
                    total_files,
                    bytes_transferred,
                    bytes_per_sec: calc_rate(bytes_transferred, transfer_start),
                    current_file: Some(entry.serve_rel_path.clone()),
                    error: None,
                },
            );
        }

        let downloaded_size = download_file_resumable(
            &client,
            &base_url,
            &token,
            entry,
            dest,
            manifest.profile,
            cancel_flag,
            &mut bytes_transferred,
            |bytes_now| {
                if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
                    last_emit = Instant::now();
                    emit_sync_progress(
                        app,
                        &SyncProgress {
                            running: true,
                            stage: "copying".to_string(),
                            completed_files: idx,
                            total_files,
                            bytes_transferred: bytes_now,
                            bytes_per_sec: calc_rate(bytes_now, transfer_start),
                            current_file: Some(entry.serve_rel_path.clone()),
                            error: None,
                        },
                    );
                }
            },
        )
        .await?;

        index_guard.index.entries.insert(
            entry.serve_rel_path.clone(),
            CachedMirrorFile {
                profile: manifest.profile,
                source_sha256_partial: entry.sha256_partial.clone(),
                local_size: downloaded_size,
            },
        );
        index_guard.dirty = true;
        copied += 1;
        if copied.is_multiple_of(10)
            && save_local_sync_index(&mirror_root, &index_guard.index).is_ok()
        {
            index_guard.dirty = false;
        }

        emit_sync_progress(
            app,
            &SyncProgress {
                running: true,
                stage: "copying".to_string(),
                completed_files: copied,
                total_files,
                bytes_transferred,
                bytes_per_sec: calc_rate(bytes_transferred, transfer_start),
                current_file: Some(entry.serve_rel_path.clone()),
                error: None,
            },
        );
        last_emit = Instant::now();
    }

    let mut lyrics_copied = 0usize;
    for (entry, dest) in &lyrics_to_download {
        check_cancelled(cancel_flag)?;
        match download_lyrics_file(
            &client,
            &base_url,
            &token,
            entry,
            dest,
            cancel_flag,
            &mut bytes_transferred,
        )
        .await
        {
            Ok(size) => {
                index_guard.index.lyrics.insert(
                    entry.serve_rel_path.clone(),
                    CachedLyricsFile {
                        sha256: entry.sha256.clone(),
                        local_size: size,
                    },
                );
                index_guard.dirty = true;
                lyrics_copied += 1;
                if (copied + lyrics_copied).is_multiple_of(10)
                    && save_local_sync_index(&mirror_root, &index_guard.index).is_ok()
                {
                    index_guard.dirty = false;
                }
            }
            // A missing or rejected sidecar must not fail the audio sync.
            Err(err) => log::warn!(
                "[SyncClient] Lyrics {} skipped: {err}",
                entry.serve_rel_path
            ),
        }

        emit_sync_progress(
            app,
            &SyncProgress {
                running: true,
                stage: "copying".to_string(),
                completed_files: copied + lyrics_copied,
                total_files,
                bytes_transferred,
                bytes_per_sec: calc_rate(bytes_transferred, transfer_start),
                current_file: Some(entry.serve_rel_path.clone()),
                error: None,
            },
        );
    }

    // Delete only files this mirror downloaded (tracked in .ciacco-sync-index.json),
    // never arbitrary audio the user keeps inside the selected mirror folder.
    let active_serve_set: HashSet<&str> = manifest
        .tracks
        .iter()
        .map(|t| t.serve_rel_path.as_str())
        .collect();
    let expected_norm: HashSet<String> = expected_paths
        .iter()
        .map(|p| path_comparison_key(p))
        .collect();

    let mut stale_paths: Vec<PathBuf> = Vec::new();
    for tracked_rel in index_guard.index.entries.keys() {
        if active_serve_set.contains(tracked_rel.as_str()) {
            continue;
        }
        let Ok(dest) = resolve_confined_mirror_path(&mirror_root, tracked_rel) else {
            continue;
        };
        // A case-only rename of the same file on a case-insensitive filesystem is not a removal.
        if !expected_norm.contains(&path_comparison_key(&dest)) {
            stale_paths.push(dest);
        }
    }
    index_guard
        .index
        .entries
        .retain(|k, _| active_serve_set.contains(k.as_str()));

    // Lyrics are pruned only when sync wrote them and they are unchanged since;
    // a hand-edited phone-side file is kept (its bookkeeping entry is dropped).
    let active_lyrics_set: HashSet<&str> = manifest
        .lyrics
        .iter()
        .map(|entry| entry.serve_rel_path.as_str())
        .collect();
    let mut stale_lyrics: Vec<PathBuf> = Vec::new();
    for (tracked_rel, cached) in index_guard.index.lyrics.iter() {
        if active_lyrics_set.contains(tracked_rel.as_str()) {
            continue;
        }
        let Ok(dest) = resolve_confined_mirror_path(&mirror_root, tracked_rel) else {
            continue;
        };
        if compute_full_sha256(&dest).ok().as_deref() == Some(cached.sha256.as_str()) {
            stale_lyrics.push(dest);
        }
    }
    index_guard
        .index
        .lyrics
        .retain(|k, _| active_lyrics_set.contains(k.as_str()));
    save_local_sync_index(&mirror_root, &index_guard.index)?;
    index_guard.dirty = false;

    let mut deleted = 0usize;
    for stale in stale_paths {
        if delete_confined_file(&mirror_root, &stale)? {
            deleted += 1;
        }
    }
    for stale in stale_lyrics {
        if delete_confined_file(&mirror_root, &stale)? {
            deleted += 1;
        }
    }
    prune_empty_subdirs(&mirror_root);

    check_cancelled(cancel_flag)?;
    emit_sync_progress(
        app,
        &SyncProgress {
            running: true,
            stage: "applying".to_string(),
            completed_files: copied,
            total_files,
            bytes_transferred,
            bytes_per_sec: calc_rate(bytes_transferred, transfer_start),
            current_file: None,
            error: None,
        },
    );

    let mirror_str = mirror_root.to_string_lossy().into_owned();
    let folders = db.get_folders().map_err(|e| e.to_string())?;
    let covered_by_visible_folder = folders.iter().any(|f| {
        f.show_in_collection
            && (is_path_under_folder(&mirror_str, &f.path)
                || canonicalize_clean(Path::new(&f.path))
                    .ok()
                    .is_some_and(|canon| {
                        is_path_under_folder(&mirror_str, &canon.to_string_lossy())
                    }))
    });
    if !covered_by_visible_folder {
        let matching_hidden_path = folders.iter().find_map(|f| {
            if f.show_in_collection {
                return None;
            }
            canonicalize_clean(Path::new(&f.path))
                .ok()
                .filter(|canon| canon == &mirror_root)
                .map(|_| f.path.as_str())
        });
        db.add_folder(matching_hidden_path.unwrap_or(&mirror_str))
            .map_err(|e| e.to_string())?;
    }

    let playlists_dir = db.custom_playlists_dir();
    let playlists_applied =
        apply_synced_playlists(&manifest.playlists, &playlists_dir, &mirror_root)?;

    indexer.index_all(db).await.map_err(|e| e.to_string())?;

    let stats_applied = apply_manifest_stats(db, &manifest, &mirror_root).await?;

    emit_sync_progress(
        app,
        &SyncProgress {
            running: false,
            stage: "done".to_string(),
            completed_files: copied,
            total_files,
            bytes_transferred,
            bytes_per_sec: calc_rate(bytes_transferred, transfer_start),
            current_file: None,
            error: None,
        },
    );

    Ok(SyncResult {
        copied,
        skipped,
        deleted,
        playlists_applied,
        stats_applied,
    })
}

async fn apply_manifest_stats(
    db: &Database,
    manifest: &SyncManifest,
    mirror_root_canon: &Path,
) -> Result<usize, String> {
    if manifest.stats.is_empty() {
        return Ok(0);
    }
    let rel_to_serve: HashMap<&str, &str> = manifest
        .tracks
        .iter()
        .map(|t| (t.rel_path.as_str(), t.serve_rel_path.as_str()))
        .collect();

    let mut entries: Vec<(String, SyncTrackStats)> = Vec::with_capacity(manifest.stats.len());
    for (rel_path, stat) in &manifest.stats {
        let Some(serve_rel) = rel_to_serve.get(rel_path.as_str()) else {
            continue;
        };
        if let Ok(local_path) = resolve_confined_mirror_path(mirror_root_canon, serve_rel) {
            entries.push((local_path.to_string_lossy().into_owned(), stat.clone()));
        }
    }

    let db_clone = db.clone();
    tokio::task::spawn_blocking(move || db_clone.apply_sync_stats_snapshot(&entries))
        .await
        .map_err(|e| format!("Failed applying sync stats: {e}"))?
        .map_err(|e| e.to_string())
}

struct SyncIndexGuard<'a> {
    mirror_root: &'a Path,
    index: LocalSyncIndex,
    dirty: bool,
}

impl Drop for SyncIndexGuard<'_> {
    fn drop(&mut self) {
        if self.dirty {
            let _ = save_local_sync_index(self.mirror_root, &self.index);
            self.dirty = false;
        }
    }
}

pub(crate) fn sync_temp_path(
    dest: &Path,
    profile: SyncProfile,
    source_sha256_partial: &str,
) -> PathBuf {
    let file_name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("track");
    let profile_tag = match profile {
        SyncProfile::Original => "orig",
        SyncProfile::Compact192 => "c192",
        SyncProfile::Compact256 => "c256",
    };
    let short_hash: String = source_sha256_partial
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let hash_tag = if short_hash.is_empty() {
        "none"
    } else {
        short_hash.as_str()
    };
    dest.with_file_name(format!("{file_name}.{profile_tag}.{hash_tag}.sync.tmp"))
}

fn cleanup_stale_sync_temps(dest: &Path, keep_tmp: &Path) {
    let Some(parent) = dest.parent() else {
        return;
    };
    let Some(file_name) = dest.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let prefix = format!("{file_name}.");
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep_tmp {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if name.starts_with(&prefix) && name.ends_with(".sync.tmp") {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_file_resumable<F: FnMut(u64)>(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    entry: &SyncTrackEntry,
    dest: &Path,
    profile: SyncProfile,
    cancel_flag: &AtomicBool,
    bytes_transferred: &mut u64,
    mut on_progress: F,
) -> Result<u64, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating mirror dir {}: {e}", parent.display()))?;
    }

    let tmp_path = sync_temp_path(dest, profile, &entry.sha256_partial);
    cleanup_stale_sync_temps(dest, &tmp_path);
    let url = format!(
        "{base_url}/file?rel={}",
        encode_url_segment(&entry.serve_rel_path)
    );

    let mut attempt_resume = fs::metadata(&tmp_path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .unwrap_or(0);

    for attempt in 0..2 {
        check_cancelled(cancel_flag)?;

        let mut req = client
            .get(&url)
            .header(AUTHORIZATION, format!("Bearer {token}"));
        if attempt_resume > 0 {
            req = req.header(RANGE, format!("bytes={attempt_resume}-"));
        }

        let mut resp = req
            .send()
            .await
            .map_err(|e| format!("Failed downloading {}: {e}", entry.serve_rel_path))?;

        if resp.status() == StatusCode::RANGE_NOT_SATISFIABLE && attempt == 0 {
            let total_from_header = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_unsatisfied_total);
            if total_from_header == Some(attempt_resume) && attempt_resume > 0 {
                let hash_matches = if profile == SyncProfile::Original {
                    attempt_resume == entry.size
                        && compute_partial_sha256(&tmp_path).ok().as_deref()
                            == Some(entry.sha256_partial.as_str())
                } else {
                    // The transcode may differ between runs; only accept a resumed
                    // temp file whose size is the one the manifest advertises.
                    entry.served_size.is_none_or(|size| attempt_resume == size)
                };
                if hash_matches {
                    fs::rename(&tmp_path, dest).map_err(|e| {
                        format!("Failed finalizing downloaded {}: {e}", dest.display())
                    })?;
                    return Ok(attempt_resume);
                }
            }
            let _ = fs::remove_file(&tmp_path);
            attempt_resume = 0;
            continue;
        }

        let status = resp.status();
        if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
            return Err(format!(
                "Server returned HTTP {status} for {}",
                entry.serve_rel_path
            ));
        }

        let is_append = status == StatusCode::PARTIAL_CONTENT && attempt_resume > 0;
        let file = if is_append {
            OpenOptions::new().create(true).append(true).open(&tmp_path)
        } else {
            attempt_resume = 0;
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp_path)
        }
        .map_err(|e| format!("Failed opening temp file {}: {e}", tmp_path.display()))?;

        let mut writer = BufWriter::new(file);
        let mut written_this_attempt = attempt_resume;

        let mut cancel_tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancel_tick.tick() => {
                    if cancel_flag.load(Ordering::SeqCst) {
                        let _ = writer.flush();
                        return Err("Sync cancelled".to_string());
                    }
                    continue;
                }
                chunk = resp.chunk() => chunk
                    .map_err(|e| format!("Failed reading chunk for {}: {e}", entry.serve_rel_path))?,
            };
            let Some(chunk) = chunk else {
                break;
            };
            if cancel_flag.load(Ordering::SeqCst) {
                let _ = writer.flush();
                return Err("Sync cancelled".to_string());
            }
            writer
                .write_all(&chunk)
                .map_err(|e| format!("Failed writing temp file {}: {e}", tmp_path.display()))?;
            let chunk_len = chunk.len() as u64;
            written_this_attempt += chunk_len;
            *bytes_transferred += chunk_len;
            on_progress(*bytes_transferred);
        }

        writer
            .flush()
            .map_err(|e| format!("Failed flushing temp file {}: {e}", tmp_path.display()))?;
        drop(writer);

        if profile == SyncProfile::Original {
            if written_this_attempt != entry.size {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Size mismatch for {}: expected {} bytes, got {}",
                    entry.serve_rel_path, entry.size, written_this_attempt
                ));
            }
            let actual_hash = compute_partial_sha256(&tmp_path).map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                format!("Failed verifying downloaded {}: {e}", entry.serve_rel_path)
            })?;
            if actual_hash != entry.sha256_partial {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Checksum mismatch for {} after download",
                    entry.serve_rel_path
                ));
            }
        } else if let Some(expected_size) = entry.served_size {
            // Compact: a stale or differently-transcoded .sync.tmp concatenated via
            // Range would otherwise be renamed into place unverified.
            if written_this_attempt != expected_size {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Size mismatch for {}: expected {} bytes, got {}",
                    entry.serve_rel_path, expected_size, written_this_attempt
                ));
            }
            if let Some(expected_hash) = entry.served_sha256_partial.as_deref() {
                let actual_hash = compute_partial_sha256(&tmp_path).map_err(|e| {
                    let _ = fs::remove_file(&tmp_path);
                    format!("Failed verifying downloaded {}: {e}", entry.serve_rel_path)
                })?;
                if actual_hash != expected_hash {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!(
                        "Checksum mismatch for {} after download",
                        entry.serve_rel_path
                    ));
                }
            }
        }

        fs::rename(&tmp_path, dest)
            .map_err(|e| format!("Failed finalizing {}: {e}", dest.display()))?;
        return Ok(written_this_attempt);
    }

    Err(format!(
        "Failed downloading {} after range retry",
        entry.serve_rel_path
    ))
}

/// Downloads one small `.lrc` sidecar, always verifying exact size and full SHA-256.
/// No range resume: the file is at most 2 MiB and a failure simply retries next sync.
async fn download_lyrics_file(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    entry: &SyncLyricsEntry,
    dest: &Path,
    cancel_flag: &AtomicBool,
    bytes_transferred: &mut u64,
) -> Result<u64, String> {
    if entry.size == 0 || entry.size > MAX_LRC_BYTES {
        return Err(format!(
            "Sidecar {} is outside the 2 MiB limit",
            entry.serve_rel_path
        ));
    }
    let Some(parent) = dest.parent() else {
        return Err(format!("Invalid lyrics destination {}", dest.display()));
    };
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed creating mirror dir {}: {e}", parent.display()))?;

    let file_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lyrics.lrc");
    let tmp_path = dest.with_file_name(format!(
        ".{file_name}.{}.sync.tmp",
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let url = format!(
        "{base_url}/file?rel={}",
        encode_url_segment(&entry.serve_rel_path)
    );

    let write_result: Result<(), String> = async {
        let mut resp = client
            .get(&url)
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| format!("Failed downloading {}: {e}", entry.serve_rel_path))?;
        if resp.status() != StatusCode::OK {
            return Err(format!(
                "Server returned HTTP {} for {}",
                resp.status(),
                entry.serve_rel_path
            ));
        }
        if resp.content_length().is_some_and(|len| len > entry.size) {
            return Err(format!(
                "Server announced more bytes than declared for {}",
                entry.serve_rel_path
            ));
        }

        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| format!("Failed opening temp file {}: {e}", tmp_path.display()))?;
        let mut writer = BufWriter::new(file);
        let mut written: u64 = 0;
        let mut cancel_tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancel_tick.tick() => {
                    if cancel_flag.load(Ordering::SeqCst) {
                        return Err("Sync cancelled".to_string());
                    }
                    continue;
                }
                chunk = resp.chunk() => chunk.map_err(|e| {
                    format!("Failed reading chunk for {}: {e}", entry.serve_rel_path)
                })?,
            };
            let Some(chunk) = chunk else {
                break;
            };
            if cancel_flag.load(Ordering::SeqCst) {
                return Err("Sync cancelled".to_string());
            }
            written += chunk.len() as u64;
            if written > entry.size || written > MAX_LRC_BYTES {
                return Err(format!(
                    "Lyrics {} exceeded its declared size",
                    entry.serve_rel_path
                ));
            }
            writer
                .write_all(&chunk)
                .map_err(|e| format!("Failed writing temp file {}: {e}", tmp_path.display()))?;
            *bytes_transferred += chunk.len() as u64;
        }
        writer
            .flush()
            .map_err(|e| format!("Failed flushing temp file {}: {e}", tmp_path.display()))?;
        Ok(())
    }
    .await;

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let written = fs::metadata(&tmp_path).map(|meta| meta.len()).unwrap_or(0);
    if written != entry.size {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Size mismatch for {}: expected {} bytes, got {written}",
            entry.serve_rel_path, entry.size
        ));
    }
    if compute_full_sha256(&tmp_path).ok().as_deref() != Some(entry.sha256.as_str()) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Checksum mismatch for {} after download",
            entry.serve_rel_path
        ));
    }
    fs::rename(&tmp_path, dest)
        .map_err(|e| format!("Failed finalizing {}: {e}", dest.display()))?;
    Ok(written)
}

fn parse_unsatisfied_total(header_val: &str) -> Option<u64> {
    let suffix = header_val.trim().strip_prefix("bytes */")?;
    suffix.trim().parse().ok()
}

fn is_mirror_track_up_to_date(
    dest: &Path,
    entry: &SyncTrackEntry,
    profile: SyncProfile,
    local_index: &LocalSyncIndex,
) -> bool {
    let Ok(meta) = fs::metadata(dest) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let local_size = meta.len();

    if profile == SyncProfile::Original {
        return local_size == entry.size
            && compute_partial_sha256(dest).ok().as_deref() == Some(entry.sha256_partial.as_str());
    }

    if let (Some(served_size), Some(served_hash)) =
        (entry.served_size, entry.served_sha256_partial.as_deref())
    {
        return local_size == served_size
            && compute_partial_sha256(dest).ok().as_deref() == Some(served_hash);
    }

    if let Some(cached) = local_index.entries.get(&entry.serve_rel_path) {
        return cached.profile == profile
            && cached.source_sha256_partial == entry.sha256_partial
            && cached.local_size == local_size;
    }

    false
}

fn is_mirror_lyrics_up_to_date(dest: &Path, entry: &SyncLyricsEntry) -> bool {
    if entry.size == 0 || entry.size > MAX_LRC_BYTES {
        return false;
    }
    let Ok(meta) = fs::metadata(dest) else {
        return false;
    };
    meta.is_file()
        && meta.len() == entry.size
        && compute_full_sha256(dest).ok().as_deref() == Some(entry.sha256.as_str())
}

fn load_local_sync_index(mirror_root: &Path) -> LocalSyncIndex {
    let path = mirror_root.join(SYNC_INDEX_FILE);
    let bytes = fs::read(path).or_else(|_| fs::read(mirror_root.join(LEGACY_SYNC_INDEX_FILE)));
    let Ok(bytes) = bytes else {
        return LocalSyncIndex::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_local_sync_index(mirror_root: &Path, index: &LocalSyncIndex) -> Result<(), String> {
    let path = mirror_root.join(SYNC_INDEX_FILE);
    let tmp = mirror_root.join(format!(
        "{SYNC_INDEX_FILE}.{}.tmp",
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let bytes =
        serde_json::to_vec(index).map_err(|e| format!("Failed serializing sync index: {e}"))?;
    fs::write(&tmp, bytes).map_err(|e| format!("Failed writing temp sync index: {e}"))?;
    if let Err(err) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed saving sync index: {err}"));
    }
    Ok(())
}

fn check_cancelled(cancel_flag: &AtomicBool) -> Result<(), String> {
    if cancel_flag.load(Ordering::SeqCst) {
        Err("Sync cancelled".to_string())
    } else {
        Ok(())
    }
}

/// Case-normalized path key so a case-only rename is not treated as a removal on
/// case-insensitive filesystems (Windows/macOS).
fn path_comparison_key(path: &Path) -> String {
    let key = path.to_string_lossy().into_owned();
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        key.to_lowercase()
    } else {
        key
    }
}

fn calc_rate(bytes: u64, started: Instant) -> f64 {
    let secs = started.elapsed().as_secs_f64();
    if secs <= 0.001 {
        0.0
    } else {
        bytes as f64 / secs
    }
}
