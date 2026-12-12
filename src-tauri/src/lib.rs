#[cfg(not(target_os = "android"))]
pub mod agent_api;
pub mod audio;
pub mod aux_windows;
pub mod db;
mod http_util;
pub mod integrations;
pub mod jobs;
pub mod models;
pub mod sync;
pub mod wallpaper_bridge;
pub mod wallpaper_project;

use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(not(target_os = "android"))]
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri::{Emitter, Manager, State};

static APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();
static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Audio files opened through the OS (file association or a second launch) before
/// the webview can consume them. The frontend drains this queue once it is ready.
struct PendingOpenFiles(Mutex<Vec<String>>);

fn audio_file_args<I: IntoIterator<Item = String>>(args: I) -> Vec<String> {
    args.into_iter()
        .filter(|arg| {
            let path = Path::new(arg);
            path.is_file() && crate::db::indexer::is_supported_audio_file(path)
        })
        .collect()
}

fn queue_open_files(app: &tauri::AppHandle, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut opened) = state.opened_paths.lock() {
            for path in &paths {
                let key = crate::db::schema::safe_path(path);
                if !opened.iter().any(|existing| existing == &key) {
                    opened.push(key);
                }
            }
            if opened.len() > 128 {
                let excess = opened.len() - 128;
                opened.drain(..excess);
            }
        }
    }
    if let Some(pending) = app.try_state::<PendingOpenFiles>() {
        if let Ok(mut queued) = pending.0.lock() {
            queued.extend(paths);
        }
    }
    let _ = app.emit("open-audio-files", ());
    #[cfg(not(target_os = "android"))]
    show_main_window(app);
}

/// Emits a `"media-control-action"` event to the Svelte frontend so queue, UI,
/// and native OS / Android media session controls stay in sync.
pub fn emit_media_control_action(action: &str) {
    #[cfg(target_os = "windows")]
    if let Some(app) = APP_HANDLE.get() {
        resume_webview_for_action(app);
    }
    if let Some(handle) = APP_HANDLE.get() {
        let _ = handle.emit("media-control-action", action);
    }
}

/// Emits `"playback-state-changed"` when the audio engine transitions tracks
/// or finishes naturally at EOF, so the frontend can resync while backgrounded.
pub fn emit_playback_state_changed() {
    if let Some(handle) = APP_HANDLE.get() {
        let _ = handle.emit("playback-state-changed", ());
    }
}

/// Tells the main window that the floating player was closed by the user, so the
/// persisted "open on startup" flag follows it. The main WebView may be suspended.
pub(crate) fn emit_floating_player_closed() {
    #[cfg(target_os = "windows")]
    if let Some(app) = APP_HANDLE.get() {
        resume_webview_for_action(app);
    }
    if let Some(handle) = APP_HANDLE.get() {
        let _ = handle.emit("floating-player-closed", ());
    }
}

/// Logs to stderr in dev; in release (no console) also to `<app data>/logs/ciacco.log`,
/// keeping the previous run as `ciacco.old.log`.
fn init_logging() {
    let mut builder =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    #[cfg(all(not(debug_assertions), not(target_os = "android")))]
    {
        let dir = crate::db::default_app_data_dir().join("logs");
        let path = dir.join("ciacco.log");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::rename(&path, dir.join("ciacco.old.log"));
        if let Ok(file) = std::fs::File::create(&path) {
            builder.target(env_logger::Target::Pipe(Box::new(file)));
        }
    }
    let _ = builder.try_init();
}

/// Returns the cached application data directory initialized during Tauri setup.
pub fn app_data_dir_cached() -> Option<&'static PathBuf> {
    APP_DATA_DIR.get()
}

/// Cancel path for the Android sync notification's "Detener" action.
#[cfg(target_os = "android")]
pub(crate) fn cancel_sync_client_from_native() {
    if let Some(state) = APP_HANDLE.get().and_then(|app| app.try_state::<AppState>()) {
        state.sync.cancel_client();
    }
}

use crate::audio::AudioEngine;
use crate::db::{Database, Indexer};
use crate::integrations::Integrations;
use crate::jobs::Job;
#[cfg(target_os = "windows")]
use crate::models::LyricsSource;
use crate::models::{
    AccentPalette, AppSettings, ArtistInfo, AutoEqModel, AutoEqProfile, CustomPlaylist,
    DirectoryEntry, DirectoryListing, EqSettings, Folder, LibrarySnapshot, LocalAlignStatus,
    LocalSyncPlan, LyricsLine, LyricsResult, PlaybackProgress, PlaybackState, Playlist,
    SimilarTrack, SyncNowPlaying, SyncProfile, SyncResult, SyncServerInfo, Track, TrackAnalysis,
};
use crate::sync::SyncManager;

pub struct AppState {
    pub db: Database,
    pub indexer: Indexer,
    pub audio: Arc<AudioEngine>,
    pub integrations: Arc<Integrations>,
    pub settings: Mutex<AppSettings>,
    pub sync: SyncManager,
    pub jobs: Arc<crate::jobs::JobManager>,
    /// `safe_path` of files the OS launched us with (file association / second
    /// launch). They may be played without being inside a configured library folder;
    /// only these exact paths are allowed, so the WebView still cannot pick others.
    pub opened_paths: Mutex<Vec<String>>,
}

// --- Library / Database IPC commands ---

#[tauri::command(async)]
fn get_folders(state: State<'_, AppState>) -> Result<Vec<Folder>, String> {
    state.db.get_folders().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn add_folder(state: State<'_, AppState>, path: String) -> Result<Folder, String> {
    state.db.add_folder(&path).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn remove_folder(state: State<'_, AppState>, folder_id: i64) -> Result<(), String> {
    state.db.remove_folder(folder_id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn index_library(state: State<'_, AppState>) -> Result<usize, String> {
    state
        .indexer
        .index_all(&state.db)
        .await
        .map_err(|e| e.to_string())
}

// --- Analysis (SoundEvaluate) IPC commands ---

fn file_mtime_ms(path: &str) -> i64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn analyze_track_row(
    db: &Database,
    track: &Track,
    force: bool,
) -> Result<TrackAnalysis, String> {
    let path = track.path.clone();
    let audio_hash = match db.get_audio_hash(track.id).map_err(|e| e.to_string())? {
        Some(hash) => hash,
        None => {
            let hash = crate::db::audio_hash_for_path(std::path::Path::new(&path))
                .ok_or_else(|| format!("No se pudo leer '{}'", path))?;
            db.set_audio_hash(track.id, &hash)
                .map_err(|e| e.to_string())?;
            hash
        }
    };
    let metadata =
        std::fs::metadata(&path).map_err(|e| format!("No se pudo leer '{}': {e}", path))?;
    let file_size = metadata.len() as i64;
    let file_mtime = file_mtime_ms(&path);

    if !force {
        if let Some(existing) = db
            .get_track_analysis(&audio_hash)
            .map_err(|e| e.to_string())?
        {
            if existing.analyzer_version == crate::audio::analysis::ANALYZER_VERSION
                && existing.file_size == file_size
                && existing.file_mtime == file_mtime
            {
                return Ok(existing);
            }
        }
    }

    let draft = crate::audio::analysis::analyze_file(&path).map_err(|e| e.to_string())?;
    let analysis = TrackAnalysis {
        audio_hash,
        track_path: path,
        file_size,
        file_mtime,
        bpm: draft.bpm,
        key_root: draft.key_root,
        mode: draft.mode.to_string(),
        key: crate::models::key_label(draft.key_root, draft.mode),
        energy: draft.energy,
        valence: draft.valence,
        arousal: draft.arousal,
        mood_label: draft.mood_label.to_string(),
        mood_source: "dsp".to_string(),
        mood_confidence: draft.mood_confidence,
        sampled: draft.sampled,
        analyzer_version: crate::audio::analysis::ANALYZER_VERSION,
        analyzed_at: now_ms(),
        features: draft.features,
    };
    db.save_track_analysis(&analysis)
        .map_err(|e| e.to_string())?;
    Ok(analysis)
}

#[tauri::command]
async fn analyze_track(
    state: State<'_, AppState>,
    track_id: i64,
    force: Option<bool>,
) -> Result<TrackAnalysis, String> {
    let db = state.db.clone();
    let track = db
        .get_track_by_id(track_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("No existe la pista {track_id}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        analyze_track_row(&db, &track, force.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn analysis_job_active(jobs: &crate::jobs::JobManager) -> bool {
    jobs.list()
        .iter()
        .any(|job| job.kind == "analyze" && !job.state.is_terminal())
}

/// Tracks whose cached analysis is missing or stale, honoring `limit` and
/// skipping unreadable files. Shared by the IPC command and the agent API.
pub(crate) fn pending_analysis_tracks(
    db: &Database,
    limit: Option<u32>,
    force: bool,
) -> Vec<Track> {
    let mut pending: Vec<Track> = Vec::new();
    let Ok(tracks) = db.get_tracks(None) else {
        return pending;
    };
    for track in tracks {
        if limit.is_some_and(|max| pending.len() >= max as usize) {
            break;
        }
        let Ok(metadata) = std::fs::metadata(&track.path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if !force {
            let up_to_date = db
                .get_audio_hash(track.id)
                .ok()
                .flatten()
                .and_then(|hash| db.get_track_analysis(&hash).ok().flatten())
                .is_some_and(|existing| {
                    existing.analyzer_version == crate::audio::analysis::ANALYZER_VERSION
                        && existing.file_size == metadata.len() as i64
                        && existing.file_mtime == file_mtime_ms(&track.path)
                });
            if up_to_date {
                continue;
            }
        }
        pending.push(track);
    }
    pending
}

/// Creates the analyze job and runs it off the async runtime. Returns its id.
pub(crate) fn start_analysis_job(
    db: Database,
    jobs: Arc<crate::jobs::JobManager>,
    tracks: Vec<Track>,
    force: bool,
) -> String {
    let (job_id, token) = jobs.create("analyze", None, None);
    if tracks.is_empty() {
        jobs.start(&job_id);
        jobs.complete(&job_id);
        return job_id;
    }
    let worker_job_id = job_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        jobs.start(&worker_job_id);
        let total = tracks.len();
        let mut failures = 0usize;
        let mut last_error = String::new();
        for (index, track) in tracks.iter().enumerate() {
            if token.is_cancelled() {
                return;
            }
            jobs.progress(
                &worker_job_id,
                index as f32 / total as f32,
                &format!("{}/{} · {}", index + 1, total, track.title),
            );
            if let Err(err) = analyze_track_row(&db, track, force) {
                failures += 1;
                log::warn!("[analysis] {}: {err}", track.path);
                last_error = err;
            }
        }
        if failures == total {
            jobs.fail(&worker_job_id, &last_error);
        } else {
            jobs.complete(&worker_job_id);
        }
    });
    job_id
}

/// Queues the library (or the first `limit` tracks) for analysis and returns the
/// job id; the frontend polls `get_job` for progress.
#[tauri::command]
async fn analyze_library(
    state: State<'_, AppState>,
    limit: Option<u32>,
    force: Option<bool>,
) -> Result<String, String> {
    if analysis_job_active(&state.jobs) {
        return Err("Ya hay un análisis en curso".to_string());
    }
    let force = force.unwrap_or(false);
    let pending = pending_analysis_tracks(&state.db, limit, force);
    Ok(start_analysis_job(
        state.db.clone(),
        Arc::clone(&state.jobs),
        pending,
        force,
    ))
}

#[tauri::command]
fn get_track_analysis(
    state: State<'_, AppState>,
    track_id: i64,
) -> Result<Option<TrackAnalysis>, String> {
    let hash = match state
        .db
        .get_audio_hash(track_id)
        .map_err(|e| e.to_string())?
    {
        Some(hash) => hash,
        None => return Ok(None),
    };
    state
        .db
        .get_track_analysis(&hash)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn find_similar_tracks(
    state: State<'_, AppState>,
    track_id: i64,
    limit: Option<u32>,
) -> Result<Vec<SimilarTrack>, String> {
    state
        .db
        .find_similar_tracks(track_id, limit.unwrap_or(20) as usize)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_job(state: State<'_, AppState>, job_id: String) -> Result<Option<Job>, String> {
    Ok(state.jobs.get(&job_id))
}

#[tauri::command]
async fn get_tracks(
    state: State<'_, AppState>,
    search: Option<String>,
) -> Result<Vec<Track>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_tracks(search.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// One IPC call for the whole library, so startup does a single Track scan.
#[tauri::command]
async fn get_library_snapshot(state: State<'_, AppState>) -> Result<LibrarySnapshot, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_library_snapshot())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_playlists(state: State<'_, AppState>) -> Result<Vec<Playlist>, String> {
    state.db.get_playlists().map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_playlist_entries(
    state: State<'_, AppState>,
    path: String,
) -> Result<Vec<String>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_playlist_entries(&path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_playlist(
    state: State<'_, AppState>,
    name: String,
    track_paths: Vec<String>,
    created_at: Option<i64>,
) -> Result<CustomPlaylist, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.create_custom_playlist(&name, &track_paths, created_at))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_playlist_tracks(
    state: State<'_, AppState>,
    path: String,
    track_paths: Vec<String>,
) -> Result<(), String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.set_custom_playlist_tracks(&path, &track_paths))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rename_playlist(
    state: State<'_, AppState>,
    path: String,
    name: String,
) -> Result<CustomPlaylist, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.rename_custom_playlist(&path, &name))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_playlist(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.delete_custom_playlist(&path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn set_track_rating(state: State<'_, AppState>, track_id: i64, rating: i32) -> Result<(), String> {
    state
        .db
        .set_track_rating(track_id, rating)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn set_track_love(state: State<'_, AppState>, track_id: i64, love: i32) -> Result<(), String> {
    state
        .db
        .set_track_love(track_id, love)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn record_track_play(state: State<'_, AppState>, track_id: i64) -> Result<(), String> {
    state
        .db
        .record_track_play(track_id)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn record_track_skip(state: State<'_, AppState>, track_id: i64) -> Result<(), String> {
    state
        .db
        .record_track_skip(track_id)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
async fn get_recently_played(
    state: State<'_, AppState>,
    limit: usize,
) -> Result<Vec<Track>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_recently_played(limit))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
async fn get_most_played(state: State<'_, AppState>, limit: usize) -> Result<Vec<Track>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_most_played(limit))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
async fn get_loved_tracks(state: State<'_, AppState>) -> Result<Vec<Track>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.get_loved_tracks())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

// --- Audio Engine IPC commands ---

/// The renderer may only open audio inside a configured library folder, so a
/// compromised WebView cannot make the engine read arbitrary files.
fn ensure_library_path_db(db: &Database, path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("Empty track path".to_string());
    }
    let folders = db.get_folders().map_err(|e| e.to_string())?;
    if !folders
        .iter()
        .any(|folder| crate::db::schema::is_path_under_folder(path, &folder.path))
    {
        return Err("Track path is outside the configured library folders".to_string());
    }
    Ok(())
}

fn ensure_library_path(state: &State<'_, AppState>, path: &str) -> Result<(), String> {
    let key = crate::db::schema::safe_path(path);
    let opened_from_os = state
        .opened_paths
        .lock()
        .map(|opened| opened.iter().any(|existing| existing == &key))
        .unwrap_or(false);
    if opened_from_os {
        return Ok(());
    }
    ensure_library_path_db(&state.db, path)
}

#[tauri::command(async)]
fn play_track(state: State<'_, AppState>, track: Track) -> Result<PlaybackState, String> {
    ensure_library_path(&state, &track.path)?;
    state.audio.play(track).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn pause_playback(state: State<'_, AppState>) -> Result<PlaybackState, String> {
    state.audio.pause().map_err(|e| e.to_string())
}

/// After a restart the frontend restores the last session paused; publishing it
/// to OS media controls lets media keys reach the app before audio is opened.
#[tauri::command(async)]
fn set_restored_track(
    state: State<'_, AppState>,
    track: Track,
    position_ms: u64,
) -> Result<(), String> {
    ensure_library_path(&state, &track.path)?;
    state
        .audio
        .set_restored_track(track, position_ms)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn resume_playback(state: State<'_, AppState>) -> Result<PlaybackState, String> {
    state.audio.resume().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn stop_playback(state: State<'_, AppState>) -> Result<PlaybackState, String> {
    state.audio.stop().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn seek_playback(state: State<'_, AppState>, position_ms: u64) -> Result<PlaybackState, String> {
    state.audio.seek(position_ms).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn set_volume(
    state: State<'_, AppState>,
    volume: f32,
    persist: Option<bool>,
) -> Result<PlaybackState, String> {
    let clamped = crate::audio::sanitize_volume(volume);
    let mut guard = state
        .settings
        .lock()
        .map_err(|_| "Settings lock poisoned".to_string())?;
    let playback = state.audio.set_volume(clamped).map_err(|e| e.to_string())?;
    guard.volume = clamped;
    // Persist on commit even when a live tick already wrote the same value into
    // memory; otherwise the final commit could never reach disk.
    if persist.unwrap_or(true) {
        if let Err(err) = state.db.save_settings(&guard) {
            log::warn!("Failed to persist volume setting: {err}");
        }
    }

    Ok(playback)
}

#[tauri::command(async)]
fn preload_next_track(state: State<'_, AppState>, track: Option<Track>) -> Result<(), String> {
    if let Some(ref next) = track {
        ensure_library_path(&state, &next.path)?;
    }
    state.audio.preload_next(track).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_playback_state(state: State<'_, AppState>) -> Result<PlaybackState, String> {
    state.audio.get_state().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_playback_progress(state: State<'_, AppState>) -> Result<PlaybackProgress, String> {
    state.audio.get_progress().map_err(|e| e.to_string())
}

/// The renderer stops polling the level meters while hidden; mirror that on the audio
/// thread too (Android has no desktop window event reporting backgrounding).
#[tauri::command]
fn set_audio_meter_enabled(window: tauri::Window, state: State<'_, AppState>, enabled: bool) {
    // A media/tray action resumes the WebView (page back to "visible") while its window
    // stays hidden; the window state is authoritative.
    #[cfg(target_os = "windows")]
    let enabled =
        enabled && window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
    #[cfg(not(target_os = "windows"))]
    let _ = &window;
    state.audio.set_meter_enabled(enabled);
}

#[tauri::command]
fn get_equalizer(state: State<'_, AppState>) -> Result<EqSettings, String> {
    Ok(state.audio.get_equalizer())
}

// Enumeration can take seconds (WASAPI probes every endpoint): keep it off the main thread.
#[tauri::command(async)]
fn list_output_devices() -> Result<Vec<String>, String> {
    Ok(crate::audio::list_output_devices())
}

#[tauri::command(async)]
fn set_equalizer(
    state: State<'_, AppState>,
    mut equalizer: EqSettings,
    persist: Option<bool>,
) -> Result<(), String> {
    crate::audio::eq::normalize_eq_settings(&mut equalizer);
    let mut guard = state
        .settings
        .lock()
        .map_err(|_| "Settings lock poisoned".to_string())?;
    if persist.unwrap_or(true) {
        let mut next = guard.clone();
        next.equalizer = equalizer.clone();
        state.db.save_settings(&next).map_err(|e| e.to_string())?;
    }
    guard.equalizer = equalizer.clone();
    state.audio.set_equalizer(equalizer);
    Ok(())
}

// --- Integrations IPC commands ---

#[tauri::command]
async fn get_lyrics(
    state: State<'_, AppState>,
    track: Track,
    allow_online: bool,
    save_lrc: bool,
    force: bool,
) -> Result<LyricsResult, String> {
    // The renderer supplies the path; only trust it inside a configured library folder
    // (or an exact file the OS launched us with) so it cannot read or write .lrc files
    // elsewhere on disk.
    let track_path = track.path.clone();
    let key = crate::db::schema::safe_path(&track_path);
    let opened_from_os = state
        .opened_paths
        .lock()
        .map(|opened| opened.iter().any(|existing| existing == &key))
        .unwrap_or(false);
    if !opened_from_os {
        let db = state.db.clone();
        tokio::task::spawn_blocking(move || ensure_library_path_db(&db, &track_path))
            .await
            .map_err(|e| e.to_string())??;
    }
    state
        .integrations
        .get_lyrics(&track, Some(&state.db), allow_online, save_lrc, force)
        .await
        .map_err(|e| e.to_string())
}

/// Downloads/installs the on-device engines the plan needs and reports their
/// state. No Python or external tools: the app fetches the verified runtimes.
#[tauri::command]
fn local_align_status(
    state: State<'_, AppState>,
    plan: LocalSyncPlan,
) -> Result<LocalAlignStatus, String> {
    #[cfg(target_os = "windows")]
    {
        let selected_model = state
            .db
            .load_settings()
            .map(|settings| settings.whisper_model_id)
            .unwrap_or_default();
        let app_data =
            app_data_dir_cached().ok_or("App data directory is not available".to_string())?;
        Ok(crate::integrations::local_align::status(
            app_data,
            plan,
            &selected_model,
        ))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (state, plan);
        Ok(LocalAlignStatus {
            supported: false,
            state: "unavailable".to_string(),
            ..LocalAlignStatus::default()
        })
    }
}

#[tauri::command]
async fn prepare_local_align(
    state: State<'_, AppState>,
    plan: LocalSyncPlan,
) -> Result<LocalAlignStatus, String> {
    #[cfg(target_os = "windows")]
    {
        let selected_model = state
            .db
            .load_settings()
            .map(|settings| settings.whisper_model_id)
            .unwrap_or_default();
        let app_data =
            app_data_dir_cached().ok_or("App data directory is not available".to_string())?;
        crate::integrations::local_align::prepare_runtime(app_data, plan, &selected_model).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (state, plan);
        Err("El motor de letras local solo está disponible en Windows por ahora".to_string())
    }
}

#[tauri::command]
fn cancel_local_align_download() {
    #[cfg(target_os = "windows")]
    crate::integrations::local_align::request_cancel();
}

#[tauri::command]
async fn remove_local_align_model() -> Result<LocalAlignStatus, String> {
    #[cfg(target_os = "windows")]
    {
        let app_data =
            app_data_dir_cached().ok_or("App data directory is not available".to_string())?;
        crate::integrations::local_align::remove_runtime(app_data).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("El motor de letras local solo está disponible en Windows por ahora".to_string())
    }
}

/// Runs one engine end to end: download what it needs, then align off the
/// async runtime. Auto never reaches here (the command picks the tier).
#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
async fn run_local_plan(
    app_data: &Path,
    track: &Track,
    reference: &str,
    timed_lines: &[LyricsLine],
    root: &Path,
    plan: LocalSyncPlan,
    selected_model: &str,
    repair: bool,
) -> Result<crate::integrations::local_align::AlignOutput, String> {
    // Whisper writes the lyric when none exists. With a reference, it adds a
    // timing pass when the plan's engine is already installed, so an existing
    // lyric never triggers a surprise download.
    let wants_whisper = plan != LocalSyncPlan::Lite
        && (reference.trim().is_empty()
            || crate::integrations::local_align::whisper_available(app_data, plan, selected_model));
    let whisper = if wants_whisper {
        Some(
            crate::integrations::local_align::ensure_whisper(app_data, plan, selected_model)
                .await?,
        )
    } else {
        None
    };
    let track = track.clone();
    let reference = reference.to_string();
    let timed_lines = timed_lines.to_vec();
    let root = root.to_path_buf();
    let model_file = crate::integrations::local_align::effective_model_file_for_plan(
        plan,
        selected_model,
        whisper.as_deref(),
    );
    tokio::task::spawn_blocking(move || {
        crate::integrations::local_align::align_track(
            &track,
            &reference,
            &timed_lines,
            &root,
            whisper.as_deref(),
            &model_file,
            plan,
            repair,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Adds word-level timings with the on-device models and returns the same
/// enhanced-LRC shape as `get_lyrics`, saving a sidecar unless the user owns one.
/// Plans `basic`/`auto` can also create the lyric (Whisper) when `lyrics_text`
/// is empty. With a reference, Lite runs wav2vec2 alone; Turbo/Studio add a
/// Whisper timing pass when their engine is already installed. Without one,
/// Auto goes straight to Studio when the GPU supports it and falls back to
/// Turbo.
#[tauri::command]
async fn align_lyrics_local(
    state: State<'_, AppState>,
    track: Track,
    lyrics_text: String,
    lyrics_lines: Vec<LyricsLine>,
    save_lrc: bool,
    plan: LocalSyncPlan,
    repair: bool,
) -> Result<LyricsResult, String> {
    ensure_library_path(&state, &track.path)?;
    align_track_local(
        &state.db,
        track,
        lyrics_text,
        lyrics_lines,
        save_lrc,
        plan,
        repair,
    )
    .await
}

/// Saves the enhanced LRC the timing studio edited, backing up any sidecar first.
#[tauri::command]
fn save_lyrics_timing(
    state: State<'_, AppState>,
    track: Track,
    lrc: String,
) -> Result<String, String> {
    ensure_library_path(&state, &track.path)?;
    crate::integrations::lyrics::write_agent_lrc(&track, &lrc, true, Some(&state.db))
}

/// Shared by the IPC command and the agent API. Alignment is Windows-only today.
#[cfg(target_os = "windows")]
pub(crate) async fn align_track_local(
    db: &Database,
    track: Track,
    lyrics_text: String,
    lyrics_lines: Vec<LyricsLine>,
    save_lrc: bool,
    plan: LocalSyncPlan,
    repair: bool,
) -> Result<LyricsResult, String> {
    {
        let selected_model = db
            .load_settings()
            .map(|settings| settings.whisper_model_id)
            .unwrap_or_default();
        let app_data =
            app_data_dir_cached().ok_or("App data directory is not available".to_string())?;
        let _analysis = crate::integrations::local_align::begin_analysis();
        let _slot = crate::integrations::local_align::lock_alignment().await;
        let root = crate::integrations::local_align::ensure_runtime(app_data).await?;
        // Auto always repairs: the extra wav2vec2 pass is cheap and gives the
        // upgrade check a real coverage number.
        let repair = repair || plan == LocalSyncPlan::Auto;
        let (used_plan, output) = if plan == LocalSyncPlan::Auto {
            if lyrics_text.trim().is_empty() {
                // No reference: the lyric has to be written, and large-v3 makes
                // the fewest text mistakes. No supported GPU → Turbo.
                match run_local_plan(
                    app_data,
                    &track,
                    "",
                    &[],
                    &root,
                    LocalSyncPlan::Medium,
                    &selected_model,
                    true,
                )
                .await
                {
                    Ok(output) => (LocalSyncPlan::Medium, output),
                    Err(_) => (
                        LocalSyncPlan::Basic,
                        run_local_plan(
                            app_data,
                            &track,
                            "",
                            &[],
                            &root,
                            LocalSyncPlan::Basic,
                            &selected_model,
                            true,
                        )
                        .await?,
                    ),
                }
            } else {
                // Existing LRC: Smart uses the installed Whisper engine for its
                // timing pass when there is one, because the CTC aligner can
                // skip quiet line openings. Without one it stays on wav2vec2,
                // so Smart never downloads a model just to re-time a lyric.
                let align_plan = [LocalSyncPlan::Medium, LocalSyncPlan::Basic]
                    .into_iter()
                    .find(|candidate| {
                        crate::integrations::local_align::whisper_available(
                            app_data,
                            *candidate,
                            &selected_model,
                        )
                    })
                    .unwrap_or(LocalSyncPlan::Lite);
                let output = run_local_plan(
                    app_data,
                    &track,
                    &lyrics_text,
                    &lyrics_lines,
                    &root,
                    align_plan,
                    &selected_model,
                    true,
                )
                .await?;
                (align_plan, output)
            }
        } else {
            (
                plan,
                run_local_plan(
                    app_data,
                    &track,
                    &lyrics_text,
                    &lyrics_lines,
                    &root,
                    plan,
                    &selected_model,
                    repair,
                )
                .await?,
            )
        };

        let saved_lrc_path = crate::integrations::lyrics::save_generated_lrc(
            &track,
            &output.lrc,
            save_lrc,
            Some(db),
        );
        let lines = crate::integrations::lyrics::parse_lrc(&output.lrc);
        let text = lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(LyricsResult {
            source: LyricsSource::Lrc,
            text,
            is_synced: true,
            lines,
            saved_lrc_path,
            has_word_timing: true,
            alignment_quality: output.quality,
            created_lyrics: output.created_lyrics,
            used_plan: Some(used_plan),
        })
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) async fn align_track_local(
    _db: &Database,
    _track: Track,
    _lyrics_text: String,
    _lyrics_lines: Vec<LyricsLine>,
    _save_lrc: bool,
    _plan: LocalSyncPlan,
    _repair: bool,
) -> Result<LyricsResult, String> {
    Err("La alineación local solo está disponible en Windows por ahora".to_string())
}

#[tauri::command]
async fn get_artist_info(
    state: State<'_, AppState>,
    artist_name: String,
    refresh_days: Option<u32>,
) -> Result<ArtistInfo, String> {
    state
        .integrations
        .get_artist_info(&artist_name, refresh_days)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_autoeq_models(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<AutoEqModel>, String> {
    state
        .integrations
        .search_autoeq_models(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_autoeq_profile(
    state: State<'_, AppState>,
    model_path: String,
) -> Result<AutoEqProfile, String> {
    state
        .integrations
        .get_autoeq_profile(&model_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_autoeq_profile(name: String, content: String) -> Result<AutoEqProfile, String> {
    crate::integrations::autoeq::import_profile_text(&content, &name).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn extract_accent_color(
    state: State<'_, AppState>,
    artwork_path: String,
) -> Result<Option<AccentPalette>, String> {
    let cover_art_dir = state.db.cover_art_dir();
    let folders = state.db.get_folders().map_err(|e| e.to_string())?;
    let allowed =
        crate::db::schema::is_path_under_folder(&artwork_path, &cover_art_dir.to_string_lossy())
            || folders
                .iter()
                .any(|folder| crate::db::schema::is_path_under_folder(&artwork_path, &folder.path));
    if !allowed {
        return Err("Artwork path is outside the cover art cache and library folders".to_string());
    }
    state
        .integrations
        .extract_accent_palette(&artwork_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_discord_presence(
    state: State<'_, AppState>,
    track: Option<Track>,
    is_playing: bool,
    position_ms: u64,
    source: Option<String>,
) -> Result<(), String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "Settings lock poisoned".to_string())?
        .clone();
    let options = integrations::discord::DiscordOptions {
        show_cover: settings.discord_show_cover,
        show_technical: settings.discord_show_technical,
        show_buttons: settings.discord_show_buttons,
        status_display: settings.discord_status_display,
    };
    state
        .integrations
        .update_discord_presence(
            track.as_ref(),
            is_playing,
            position_ms,
            source.as_deref(),
            options,
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn clear_discord_presence(state: State<'_, AppState>) -> Result<(), String> {
    state
        .integrations
        .clear_discord_presence()
        .await
        .map_err(|e| e.to_string())
}

// --- LAN Sync IPC commands ---

/// Snapshot of local playback served by the LAN `/now-playing` endpoint.
pub(crate) fn now_playing_snapshot(audio: &AudioEngine, device: &str) -> SyncNowPlaying {
    let state = match audio.get_state() {
        Ok(state) => state,
        Err(_) => {
            return SyncNowPlaying {
                device: device.to_string(),
                ..Default::default()
            }
        }
    };
    let (title, artist, album, duration_ms) = match state.current_track.as_ref() {
        Some(track) => (
            (!track.title.trim().is_empty()).then(|| track.title.clone()),
            (!track.artists.is_empty()).then(|| track.artists.join(", ")),
            (!track.album_title.trim().is_empty()).then(|| track.album_title.clone()),
            track.duration_ms,
        ),
        None => (None, None, None, state.duration_ms),
    };
    SyncNowPlaying {
        device: device.to_string(),
        is_playing: state.is_playing && !state.is_paused,
        is_paused: state.is_paused && title.is_some(),
        title,
        artist,
        album,
        position_ms: state.position_ms,
        duration_ms,
        updated_at: 0,
    }
}

fn lan_now_playing_fn(audio: &Arc<AudioEngine>) -> crate::sync::server::NowPlayingFn {
    let audio = Arc::clone(audio);
    let device = crate::sync::discovery::device_name();
    Arc::new(move || now_playing_snapshot(&audio, &device))
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncControlEvent {
    action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    position_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    volume: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

/// Remote transport from a paired phone: the frontend owns playback state, so it
/// runs the action (and the WebView is woken first when suspended).
pub(crate) fn emit_sync_control(command: crate::sync::server::SyncControlCommand) {
    #[cfg(target_os = "windows")]
    if let Some(app) = APP_HANDLE.get() {
        resume_webview_for_action(app);
    }
    if let Some(handle) = APP_HANDLE.get() {
        let _ = handle.emit(
            "sync-control",
            SyncControlEvent {
                action: command.action,
                position_ms: command.position_ms,
                volume: command.volume,
                path: command.source_path,
            },
        );
    }
}

fn lan_control_fn() -> crate::sync::server::ControlFn {
    Arc::new(|command| {
        emit_sync_control(command);
        Ok(())
    })
}

#[tauri::command]
async fn start_lan_sync_server(
    state: State<'_, AppState>,
    profile: SyncProfile,
) -> Result<SyncServerInfo, String> {
    let (token, port) = {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "Settings lock poisoned".to_string())?;
        if settings.sync_token.trim().is_empty() {
            settings.sync_token = crate::sync::server::generate_sync_token();
        }
        settings.sync_enabled = true;
        settings.sync_profile = profile;
        let token = settings.sync_token.clone();
        let port = settings.sync_port;
        state
            .db
            .save_settings(&settings)
            .map_err(|e| e.to_string())?;
        (token, port)
    };
    let info = state
        .sync
        .start_server(
            &state.db,
            profile,
            lan_now_playing_fn(&state.audio),
            lan_control_fn(),
            token,
            port,
        )
        .await?;
    if info.port != 0 {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "Settings lock poisoned".to_string())?;
        if settings.sync_port != info.port {
            settings.sync_port = info.port;
            let _ = state.db.save_settings(&settings);
        }
    }
    Ok(info)
}

#[tauri::command]
async fn stop_lan_sync_server(state: State<'_, AppState>) -> Result<(), String> {
    state.sync.stop_server().await;
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| "Settings lock poisoned".to_string())?;
    settings.sync_enabled = false;
    state
        .db
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn save_sync_pairing(
    state: State<'_, AppState>,
    url: String,
    token: Option<String>,
) -> Result<crate::sync::pairing_store::SyncPairing, String> {
    crate::sync::pairing_store::save_pairing(&state.db, &url, token.as_deref())
}

#[tauri::command]
fn load_sync_pairing(
    state: State<'_, AppState>,
) -> Result<Option<crate::sync::pairing_store::SyncPairing>, String> {
    crate::sync::pairing_store::load_pairing(&state.db)
}

#[tauri::command]
fn forget_sync_pairing(state: State<'_, AppState>) -> Result<(), String> {
    crate::sync::pairing_store::forget_pairing(&state.db)
}

#[tauri::command]
async fn get_lan_sync_status(state: State<'_, AppState>) -> Result<SyncServerInfo, String> {
    Ok(state.sync.server_status().await)
}

/// Best-effort live playback of the paired PC; `None` means no pairing or the
/// PC is not reachable right now.
#[tauri::command]
async fn get_lan_sync_now_playing(
    state: State<'_, AppState>,
) -> Result<Option<SyncNowPlaying>, String> {
    Ok(crate::sync::client::fetch_remote_now_playing(&state.db).await)
}

#[tauri::command]
async fn start_lan_sync_client(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pairing_url: String,
    token: Option<String>,
    target_dir: Option<String>,
) -> Result<SyncResult, String> {
    let guard = state.sync.acquire_client_run()?;
    let cancel_flag = guard.cancel_flag();
    crate::sync::client::run_lan_sync_client(
        state.db.clone(),
        &state.indexer,
        Some(app),
        pairing_url,
        token,
        target_dir,
        cancel_flag,
    )
    .await
}

#[tauri::command]
fn cancel_lan_sync_client(state: State<'_, AppState>) -> Result<(), String> {
    state.sync.cancel_client();
    Ok(())
}

/// Sends a transport command to the paired PC (phone remote control).
#[tauri::command]
async fn send_lan_sync_control(
    state: State<'_, AppState>,
    action: String,
    position_ms: Option<u64>,
    volume: Option<f32>,
    serve_rel_path: Option<String>,
) -> Result<(), String> {
    crate::sync::client::send_remote_control(
        &state.db,
        &action,
        position_ms,
        volume,
        serve_rel_path.as_deref(),
    )
    .await
}

/// Plays a track of the local mirror on the paired PC. The mirror-relative path
/// is what the PC's manifest uses to resolve its own source file.
#[tauri::command]
async fn play_on_paired_pc(state: State<'_, AppState>, track_path: String) -> Result<(), String> {
    crate::sync::client::play_track_on_remote(&state.db, &track_path).await
}

#[tauri::command]
async fn discover_lan_sync_servers() -> Result<Vec<crate::models::DiscoveredSyncServer>, String> {
    // Android drops inbound multicast without the Wi-Fi multicast lock.
    #[cfg(target_os = "android")]
    let _multicast_lock = crate::sync::discovery::AndroidMulticastLock::acquire();
    tokio::task::spawn_blocking(|| {
        crate::sync::discovery::discover(crate::sync::discovery::DISCOVERY_TIMEOUT)
    })
    .await
    .map_err(|e| format!("Discovery task failed: {e}"))
}

// --- Settings & Window IPC commands ---

#[tauri::command(async)]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state
        .settings
        .lock()
        .map(|s| s.clone())
        .map_err(|_| "Settings lock poisoned".to_string())
}

#[tauri::command(async)]
fn update_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mut settings: AppSettings,
    persist: Option<bool>,
) -> Result<AppSettings, String> {
    settings.volume = crate::audio::sanitize_volume(settings.volume);
    settings.crossfade_seconds = settings.crossfade_seconds.min(10);
    crate::audio::eq::normalize_eq_settings(&mut settings.equalizer);

    let mut guard = state
        .settings
        .lock()
        .map_err(|_| "Settings lock poisoned".to_string())?;
    // A stale client copy must not wipe the stable LAN sync token.
    if settings.sync_token.trim().is_empty() {
        settings.sync_token = guard.sync_token.clone();
    }
    let volume_changed = (guard.volume - settings.volume).abs() > f32::EPSILON;
    let device_changed = guard.output_device != settings.output_device;

    if persist.unwrap_or(true) {
        state
            .db
            .save_settings(&settings)
            .map_err(|e| e.to_string())?;
    }

    state.audio.set_equalizer(settings.equalizer.clone());
    state.audio.set_crossfade(settings.crossfade_seconds);
    state.audio.set_replay_gain_mode(settings.replay_gain_mode);
    if device_changed {
        if let Err(err) = state
            .audio
            .set_output_device(settings.output_device.clone())
        {
            log::warn!("Failed to switch audio output device: {err}");
        }
    }
    if volume_changed {
        state
            .audio
            .set_volume(settings.volume)
            .map_err(|e| e.to_string())?;
    }

    *guard = settings.clone();
    drop(guard);
    // Auxiliary windows mirror the theme/accent without sharing this WebView.
    let _ = app.emit("settings-changed", ());
    Ok(settings)
}

fn build_quick_paths() -> Vec<DirectoryEntry> {
    let mut quick = Vec::new();

    #[cfg(target_os = "android")]
    {
        let candidates = [
            ("Storage", "/storage/emulated/0"),
            ("Music", "/storage/emulated/0/Music"),
            ("Download", "/storage/emulated/0/Download"),
            ("Syncthing", "/storage/emulated/0/Syncthing"),
        ];
        for (name, raw) in candidates {
            let p = Path::new(raw);
            if p.is_dir() {
                quick.push(DirectoryEntry {
                    name: name.to_string(),
                    path: raw.to_string(),
                });
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let candidates: [(&str, Option<PathBuf>); 3] = [
            ("Music", dirs::audio_dir()),
            ("Home", dirs::home_dir()),
            ("Downloads", dirs::download_dir()),
        ];
        for (name, maybe_path) in candidates {
            if let Some(p) = maybe_path {
                if p.is_dir() {
                    quick.push(DirectoryEntry {
                        name: name.to_string(),
                        path: p.to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }

    quick
}

fn default_browse_root() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        PathBuf::from("/storage/emulated/0")
    }

    #[cfg(not(target_os = "android"))]
    {
        dirs::home_dir().unwrap_or_else(|| {
            if cfg!(windows) {
                PathBuf::from("C:\\")
            } else {
                PathBuf::from("/")
            }
        })
    }
}

#[cfg(any(target_os = "android", test))]
fn android_parent_path(requested: &Path) -> Option<String> {
    let raw = requested.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    if trimmed == "/storage" || !trimmed.starts_with("/storage/") {
        return None;
    }
    if trimmed == "/storage/emulated/0" || trimmed == "/storage/emulated" {
        return Some("/storage".to_string());
    }
    let idx = trimmed.rfind('/')?;
    let parent = &trimmed[..idx];
    if parent == "/storage" || parent.starts_with("/storage/") {
        Some(parent.to_string())
    } else {
        None
    }
}

fn list_directory_entries_impl(path: Option<String>) -> Result<DirectoryListing, String> {
    let requested = path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_browse_root);

    if !requested.exists() {
        return Err(format!("Directory does not exist: {}", requested.display()));
    }
    if !requested.is_dir() {
        return Err(format!("Path is not a directory: {}", requested.display()));
    }

    let read_dir = std::fs::read_dir(&requested)
        .map_err(|e| format!("Cannot read directory {}: {e}", requested.display()))?;

    let mut entries = Vec::new();
    for item in read_dir {
        let Ok(entry) = item else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let entry_path = entry.path();
        let is_dir = entry
            .file_type()
            .map(|ft| ft.is_dir() || (ft.is_symlink() && entry_path.is_dir()))
            .unwrap_or_else(|_| entry_path.is_dir());
        if !is_dir {
            continue;
        }
        entries.push(DirectoryEntry {
            name,
            path: entry_path.to_string_lossy().into_owned(),
        });
    }

    entries.sort_by_cached_key(|e| (e.name.to_lowercase(), e.name.clone()));

    let current_path = requested.to_string_lossy().into_owned();

    #[cfg(target_os = "android")]
    let parent_path = android_parent_path(&requested);

    #[cfg(not(target_os = "android"))]
    let parent_path = requested
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned());

    Ok(DirectoryListing {
        current_path,
        parent_path,
        entries,
        quick_paths: build_quick_paths(),
    })
}

#[tauri::command(async)]
fn list_directory_entries(path: Option<String>) -> Result<DirectoryListing, String> {
    list_directory_entries_impl(path)
}

#[tauri::command(async)]
fn reveal_in_folder(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Path cannot be empty".to_string());
    }
    // Explorer on a UNC path authenticates to the remote host; only reveal library files.
    ensure_library_path(&state, trimmed)?;

    #[cfg(target_os = "android")]
    {
        return Err("Reveal in folder is not supported on Android".to_string());
    }

    #[cfg(not(target_os = "android"))]
    {
        let target = Path::new(trimmed);
        if !target.exists() {
            return Err(format!("Path does not exist: {trimmed}"));
        }

        #[cfg(target_os = "windows")]
        {
            let normalized = trimmed.replace('/', "\\");
            let mut cmd = Command::new("explorer");
            if target.is_dir() {
                cmd.arg(&normalized);
            } else {
                cmd.arg(format!("/select,{normalized}"));
            }
            cmd.spawn()
                .map_err(|e| format!("Failed to open Explorer: {e}"))?;
            return Ok(());
        }

        #[cfg(target_os = "macos")]
        {
            Command::new("open")
                .arg("-R")
                .arg(trimmed)
                .spawn()
                .map_err(|e| format!("Failed to open Finder: {e}"))?;
            return Ok(());
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let dir = if target.is_dir() {
                target
            } else {
                target.parent().unwrap_or(target)
            };
            Command::new("xdg-open")
                .arg(dir)
                .spawn()
                .map_err(|e| format!("Failed to open file manager: {e}"))?;
            return Ok(());
        }

        #[allow(unreachable_code)]
        Err("Unsupported operating system".to_string())
    }
}

#[tauri::command]
fn window_minimize(window: tauri::Window) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        window.minimize().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = window;
        Ok(())
    }
}

#[tauri::command]
fn window_toggle_maximize(window: tauri::Window) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        if window.is_maximized().unwrap_or(false) {
            window.unmaximize().map_err(|e| e.to_string())
        } else {
            window.maximize().map_err(|e| e.to_string())
        }
    }
    #[cfg(target_os = "android")]
    {
        let _ = window;
        Ok(())
    }
}

/// Drains files queued by an OS file association or a second app launch.
#[tauri::command]
fn take_pending_open_files(app: tauri::AppHandle) -> Vec<String> {
    app.try_state::<PendingOpenFiles>()
        .and_then(|pending| {
            pending
                .0
                .lock()
                .ok()
                .map(|mut queued| std::mem::take(&mut *queued))
        })
        .unwrap_or_default()
}

#[tauri::command]
fn window_close(window: tauri::Window) -> Result<(), String> {
    // Closing keeps the app (and the music) running in the tray; "Salir" in the tray quits.
    #[cfg(not(target_os = "android"))]
    {
        window.hide().map_err(|e| e.to_string())?;
        after_main_window_hidden(window.app_handle(), window.label());
        Ok(())
    }
    #[cfg(target_os = "android")]
    {
        let _ = window;
        Ok(())
    }
}

/// Tray items whose text follows playback; managed so `update_tray` can reach them.
#[cfg(not(target_os = "android"))]
struct TrayItems {
    now_playing: MenuItem<tauri::Wry>,
    play_pause: MenuItem<tauri::Wry>,
}

/// Called by the frontend on every track/play-state change.
#[tauri::command]
fn update_tray(
    app: tauri::AppHandle,
    title: Option<String>,
    artist: Option<String>,
    playing: bool,
) {
    #[cfg(not(target_os = "android"))]
    {
        let label = match (&title, &artist) {
            (Some(t), Some(a)) if !a.is_empty() => format!("{t} · {a}"),
            (Some(t), _) => t.clone(),
            _ => "Nada en reproducción".to_string(),
        };
        if let Some(items) = app.try_state::<TrayItems>() {
            // Windows truncates long menu items badly; keep it readable.
            let short: String = if label.chars().count() > 48 {
                label.chars().take(47).chain(std::iter::once('…')).collect()
            } else {
                label.clone()
            };
            let _ = items.now_playing.set_text(short);
            let _ = items
                .play_pause
                .set_text(if playing { "Pausar" } else { "Reproducir" });
        }
        if let Some(tray) = app.tray_by_id("main") {
            let tip = if title.is_some() {
                format!("Ciacco\n{label}")
            } else {
                "Ciacco".into()
            };
            // Windows caps tray tooltips at 127 chars.
            let _ = tray.set_tooltip(Some(tip.chars().take(127).collect::<String>()));
        }
    }
    #[cfg(target_os = "android")]
    let _ = (app, title, artist, playing);
}

/// Whether the WebView2 renderer is currently suspended to trim tray memory.
#[cfg(target_os = "windows")]
static WEBVIEW_SUSPENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bumped on every tray/media action so a stale re-suspend timer can detect newer input.
#[cfg(target_os = "windows")]
static WEBVIEW_ACTION_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Invalidates older TrySuspend completion callbacks when a newer call supersedes them.
#[cfg(target_os = "windows")]
static WEBVIEW_SUSPEND_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Tracks the main window's minimized state so window events only act on transitions.
#[cfg(not(target_os = "android"))]
static MAIN_WINDOW_MINIMIZED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn engine_needs_frontend(app: &tauri::AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|state| state.audio.needs_frontend())
}

/// Suspends/resumes the WebView2 renderer. The Rust audio engine lives on its own
/// thread, so playback keeps running while the window sits in the tray.
#[cfg(target_os = "windows")]
fn set_webview_suspended(
    app: &tauri::AppHandle,
    label: &str,
    suspended: bool,
    show_controller: bool,
) {
    use std::sync::atomic::Ordering;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::Interface;

    let Some(webview_window) = app.get_webview_window(label) else {
        return;
    };
    let _ = webview_window.with_webview(move |webview| unsafe {
        let controller = webview.controller();
        let gen = WEBVIEW_SUSPEND_GEN.fetch_add(1, Ordering::AcqRel) + 1;
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core3) = core.cast::<ICoreWebView2_3>() else {
            return;
        };
        if suspended {
            // TrySuspend rejects calls while the controller reports itself visible; hiding
            // the Tauri window only hides its HWND, not the WebView2 controller.
            let _ = controller.SetIsVisible(false);
            let handler = webview2_com::TrySuspendCompletedHandler::create(Box::new(
                move |error, is_suspended| {
                    if error.is_err() || !is_suspended {
                        log::debug!("[WebView] TrySuspend was rejected by the renderer");
                        // A late callback from an older attempt must not clobber a newer state.
                        if WEBVIEW_SUSPEND_GEN.load(Ordering::Acquire) == gen {
                            WEBVIEW_SUSPENDED.store(false, Ordering::Release);
                        }
                    } else {
                        log::debug!("[WebView] Renderer suspended");
                    }
                    Ok(())
                },
            ));
            WEBVIEW_SUSPENDED.store(true, Ordering::Release);
            // ERROR_INVALID_STATE comes back synchronously and never invokes the handler.
            if let Err(err) = core3.TrySuspend(&handler) {
                log::debug!("[WebView] TrySuspend failed: {err}");
                if WEBVIEW_SUSPEND_GEN.load(Ordering::Acquire) == gen {
                    WEBVIEW_SUSPENDED.store(false, Ordering::Release);
                }
            }
        } else {
            WEBVIEW_SUSPENDED.store(false, Ordering::Release);
            let _ = core3.Resume();
            // A wake while the window stays hidden (media key, tray action) must not
            // restart compositing: only a window that is on screen should draw.
            if show_controller {
                let _ = controller.SetIsVisible(true);
            }
        }
    });
}

/// Stops compositing without freezing the renderer: a tray-hidden window still needs
/// the JS queue running for the EOF hand-off, but nothing has to draw off screen.
#[cfg(target_os = "windows")]
fn set_webview_hidden(app: &tauri::AppHandle, label: &str) {
    let Some(webview_window) = app.get_webview_window(label) else {
        return;
    };
    let _ = webview_window.with_webview(|webview| unsafe {
        let _ = webview.controller().SetIsVisible(false);
    });
}

/// Keeps checking until the hidden renderer can be frozen: the window must stay hidden
/// and the engine must stop needing its JS queue (playback stopped, EOF hand-off done).
#[cfg(target_os = "windows")]
fn schedule_webview_suspend_check(app: &tauri::AppHandle, epoch: u64) {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;

    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if WEBVIEW_ACTION_EPOCH.load(Ordering::Acquire) != epoch {
            return;
        }
        let hidden = app
            .get_webview_window("main")
            .and_then(|window| window.is_visible().ok())
            .is_some_and(|visible| !visible);
        if !hidden {
            return;
        }
        if engine_needs_frontend(&app) {
            continue;
        }
        // Decide on the main thread: a show/close that lands in between then wins.
        let (tx, rx) = mpsc::channel();
        let suspend_app = app.clone();
        let retry = app
            .run_on_main_thread(move || {
                let retry = if WEBVIEW_ACTION_EPOCH.load(Ordering::Acquire) != epoch {
                    false
                } else {
                    let hidden = suspend_app
                        .get_webview_window("main")
                        .and_then(|window| window.is_visible().ok())
                        .is_some_and(|visible| !visible);
                    if !hidden {
                        false
                    } else if engine_needs_frontend(&suspend_app) {
                        true
                    } else {
                        set_webview_suspended(&suspend_app, "main", true, false);
                        false
                    }
                };
                let _ = tx.send(retry);
            })
            .is_ok()
            && matches!(rx.recv_timeout(std::time::Duration::from_secs(2)), Ok(true));
        if !retry {
            return;
        }
    });
}

/// Tray and media keys are handled in JS, which is frozen while suspended: wake the
/// WebView for the action, then suspend again once it has been idle for a moment.
#[cfg(target_os = "windows")]
fn resume_webview_for_action(app: &tauri::AppHandle) {
    use std::sync::atomic::Ordering;

    // Every action extends the awake window, even when a previous action already woke
    // the renderer: otherwise a stale timer can freeze it right after the new action.
    let epoch = WEBVIEW_ACTION_EPOCH.fetch_add(1, Ordering::AcqRel) + 1;
    // Wake on the main thread: the decision then cannot interleave with a suspend task
    // that already passed its epoch check.
    let wake_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        if WEBVIEW_SUSPENDED.swap(false, Ordering::Acquire) {
            // The window is hidden here (only a hidden renderer gets suspended), so the
            // wake resumes JS without restarting compositing.
            set_webview_suspended(&wake_app, "main", false, false);
        }
    });
    schedule_webview_suspend_check(app, epoch);
}

#[cfg(not(target_os = "android"))]
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        MAIN_WINDOW_MINIMIZED.store(false, std::sync::atomic::Ordering::Release);
        if let Some(state) = app.try_state::<AppState>() {
            state.audio.set_meter_enabled(true);
        }
        #[cfg(target_os = "windows")]
        {
            // Abort a pending re-suspend from a tray action: the window is visible again.
            WEBVIEW_ACTION_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            set_webview_memory_low(app, "main", false);
            set_webview_suspended(app, "main", false, true);
        }
    }
}

/// Applies the background cost cuts once the main window leaves the screen.
#[cfg(not(target_os = "android"))]
fn after_main_window_hidden(app: &tauri::AppHandle, label: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        state.audio.set_meter_enabled(false);
    }
    #[cfg(target_os = "windows")]
    {
        set_webview_memory_low(app, label, true);
        // Suspending freezes the JS queue that advances tracks at EOF, so only pause
        // the renderer once the engine stops needing it; otherwise keep re-checking
        // while playback winds down.
        if engine_needs_frontend(app) {
            // The renderer must stay alive for the EOF hand-off, so it cannot be
            // suspended yet; hiding it from the compositor stops the drawing anyway.
            set_webview_hidden(app, label);
            let epoch = WEBVIEW_ACTION_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
            schedule_webview_suspend_check(app, epoch);
        } else {
            set_webview_suspended(app, label, true, false);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = label;
}

#[cfg(not(target_os = "android"))]
fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let now_playing = MenuItem::with_id(app, "now", "Nada en reproducción", false, None::<&str>)?;
    let prev_item = MenuItem::with_id(app, "prev", "Anterior", true, None::<&str>)?;
    let play_pause = MenuItem::with_id(app, "toggle", "Reproducir", true, None::<&str>)?;
    let next_item = MenuItem::with_id(app, "next", "Siguiente", true, None::<&str>)?;
    let show_item = MenuItem::with_id(app, "show", "Mostrar Ciacco", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &now_playing,
            &PredefinedMenuItem::separator(app)?,
            &prev_item,
            &play_pause,
            &next_item,
            &PredefinedMenuItem::separator(app)?,
            &show_item,
            &quit_item,
        ],
    )?;
    app.manage(TrayItems {
        now_playing,
        play_pause,
    });

    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Ciacco")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            // The frontend owns the queue; "ui-toggle" runs its full play/pause (incl. restored sessions).
            "toggle" => emit_media_control_action("ui-toggle"),
            "next" => emit_media_control_action("next"),
            "prev" => emit_media_control_action("previous"),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

fn resolve_app_data_dir(app: &tauri::App) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        app.path()
            .app_data_dir()
            .ok()
            .unwrap_or_else(crate::db::default_app_data_dir)
    }

    #[cfg(not(target_os = "android"))]
    {
        if dirs::config_dir().is_some() {
            crate::db::default_app_data_dir()
        } else {
            app.path()
                .app_data_dir()
                .ok()
                .unwrap_or_else(crate::db::default_app_data_dir)
        }
    }
}

#[cfg(target_os = "windows")]
fn set_webview_memory_low(app: &tauri::AppHandle, label: &str, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let Some(webview_window) = app.get_webview_window(label) else {
        return;
    };
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    let _ = webview_window.with_webview(move |webview| unsafe {
        if let Ok(core) = webview.controller().CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ = core19.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}

/// The Windows media flyout resolves the session's app name from the process
/// AUMID. Unset (dev runs from `target/debug/dafhi.exe`), it falls back to the
/// bare exe name, which is unregistered and shows as "Aplicación desconocida".
/// The NSIS shortcut registers `com.dbqp01.dafhi` as "Ciacco", so adopting that
/// ID lets SMTC and taskbar grouping resolve the same app.
#[cfg(target_os = "windows")]
fn register_windows_app_identity() {
    let aumid = "com.dbqp01.dafhi";
    if let Ok(exe) = std::env::current_exe() {
        if let Ok((key, _)) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .create_subkey(format!("Software\\Classes\\AppUserModelId\\{aumid}"))
        {
            let _ = key.set_value("DisplayName", &"Ciacco");
            let _ = key.set_value("IconUri", &format!("{},0", exe.display()));
        }
    }
    let wide: Vec<u16> = aumid.encode_utf16().chain(std::iter::once(0)).collect();
    if let Err(err) = unsafe {
        windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::PCWSTR(
            wide.as_ptr(),
        ))
    } {
        log::warn!("[MediaControls] SetCurrentProcessExplicitAppUserModelID failed: {err}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();

    #[cfg(target_os = "windows")]
    register_windows_app_identity();

    let builder = tauri::Builder::default();

    // Registered first: a second launch (including "Open with") forwards its argv
    // to the running instance and exits.
    #[cfg(not(target_os = "android"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        // `ciacco` relaunches with --tray; keep the window hidden in that case.
        let hidden = argv.iter().any(|arg| arg == "--tray");
        queue_open_files(app, audio_file_args(argv));
        if !hidden {
            show_main_window(app);
        }
    }));

    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());

    // Mobile-only: the phone scans the PC's pairing QR.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());

    builder
        .on_window_event(|window, event| {
            // Alt+F4 / taskbar "Cerrar ventana" also go to the tray instead of quitting.
            #[cfg(not(target_os = "android"))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                    after_main_window_hidden(window.app_handle(), window.label());
                }
            }
            #[cfg(not(target_os = "android"))]
            if let tauri::WindowEvent::Resized(..) = event {
                if window.label() == "main" {
                    let minimized = window.is_minimized().unwrap_or(false);
                    if MAIN_WINDOW_MINIMIZED.swap(minimized, std::sync::atomic::Ordering::AcqRel)
                        != minimized
                    {
                        if let Some(state) = window.app_handle().try_state::<AppState>() {
                            state.audio.set_meter_enabled(!minimized);
                        }
                        #[cfg(target_os = "windows")]
                        set_webview_memory_low(window.app_handle(), window.label(), minimized);
                    }
                }
            }
            #[cfg(target_os = "windows")]
            if let tauri::WindowEvent::Focused(focused) = event {
                if window.label() == "main" {
                    set_webview_memory_low(window.app_handle(), window.label(), !focused);
                    // Focus returning means the window is on screen again; re-arm the
                    // meters even if a minimize/restore resize event was missed.
                    if *focused {
                        if let Some(state) = window.app_handle().try_state::<AppState>() {
                            state.audio.set_meter_enabled(true);
                        }
                    }
                }
            }
            #[cfg(target_os = "android")]
            let _ = (window, event);
        })
        .setup(|app| {
            let _ = APP_HANDLE.set(app.handle().clone());
            // `ciacco` launches the app hidden when no instance is running.
            #[cfg(not(target_os = "android"))]
            if std::env::args().any(|arg| arg == "--tray") {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            app.manage(PendingOpenFiles(Mutex::new(Vec::new())));
            let app_data_dir = resolve_app_data_dir(app);
            let _ = APP_DATA_DIR.set(app_data_dir.clone());
            crate::db::migrate_legacy_layout(&app_data_dir);
            let db = Database::open_at_recovering(app_data_dir.clone()).map_err(|err| {
                log::error!("Failed to initialize Ciacco database handle: {err}");
                err
            })?;

            #[cfg(target_os = "android")]
            {
                if let Ok(folders) = db.get_folders() {
                    if folders.is_empty() {
                        if let Some(music_dir) = crate::db::default_music_dir() {
                            if let Some(path_str) = music_dir.to_str() {
                                if let Err(err) = db.add_folder(path_str) {
                                    log::warn!(
                                        "Failed to auto-add default Android music folder {path_str}: {err}"
                                    );
                                }
                            }
                        }
                    }
                }
            }

            let mut loaded_settings = db.load_settings().unwrap_or_else(|err| {
                log::warn!("Failed to load v2 settings, using defaults: {err}");
                AppSettings::default()
            });
            loaded_settings.volume = crate::audio::sanitize_volume(loaded_settings.volume);
            loaded_settings.crossfade_seconds = loaded_settings.crossfade_seconds.min(10);

            let audio = Arc::new(AudioEngine::new());
            let _ = audio.set_volume(loaded_settings.volume);
            audio.set_equalizer(loaded_settings.equalizer.clone());
            loaded_settings.equalizer = audio.get_equalizer();
            audio.set_crossfade(loaded_settings.crossfade_seconds);
            audio.set_replay_gain_mode(loaded_settings.replay_gain_mode);
            if loaded_settings.output_device.is_some() {
                if let Err(err) = audio.set_output_device(loaded_settings.output_device.clone()) {
                    log::warn!("Failed to restore audio output device: {err}");
                }
            }
            // Windows SMTC (media keys, volume flyout) needs the main window's HWND.
            #[cfg(target_os = "windows")]
            let hwnd = app
                .get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as usize);
            #[cfg(not(target_os = "windows"))]
            let hwnd = None;
            let _ = audio.init_media_controls(hwnd);

            let backfill_db = db.clone();
            let app_state = AppState {
                db,
                indexer: Indexer::new(),
                audio,
                integrations: Arc::new(Integrations::with_app_data_dir(&app_data_dir)),
                settings: Mutex::new(loaded_settings),
                sync: SyncManager::new(),
                jobs: Arc::new(crate::jobs::JobManager::new()),
                opened_paths: Mutex::new(Vec::new()),
            };

            app.manage(app_state);

            // Wallpaper Engine scene: writes ciacco-live.js / ciacco-lyrics.js
            // into the installed project folder (desktop only).
            #[cfg(not(target_os = "android"))]
            crate::wallpaper_bridge::start(app.handle().clone());

            // Loopback API for the `ciacco` CLI/MCP; the port and token live in
            // agent.json so each launch gets a fresh credential.
            #[cfg(not(target_os = "android"))]
            {
                let handle = app.handle().clone();
                let app_data = app_data_dir.clone();
                tauri::async_runtime::spawn(async move {
                    let ctx = {
                        let state = handle.state::<AppState>();
                        crate::agent_api::AgentApiContext {
                            token: String::new(),
                            db: state.db.clone(),
                            jobs: Arc::clone(&state.jobs),
                            audio: Arc::clone(&state.audio),
                            integrations: Arc::clone(&state.integrations),
                            app_data_dir: app_data.clone(),
                        }
                    };
                    if let Err(err) = crate::agent_api::start(ctx).await {
                        log::warn!("[AgentAPI] {err}");
                    }
                });
            }

            // Rows indexed before v16 have no AudioHash; fill them in the background
            // so app-private lyrics and future analysis can find their track.
            std::thread::spawn(move || match backfill_db.backfill_audio_hashes() {
                Ok(0) => {}
                Ok(count) => log::info!("[AudioHash] backfilled {count} tracks"),
                Err(err) => log::warn!("[AudioHash] backfill failed: {err}"),
            });

            // Android: a client sync interrupted by the OS resumes silently.
            #[cfg(target_os = "android")]
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<AppState>();
                    let pairing = match crate::sync::pairing_store::load_pairing(&state.db) {
                        Ok(Some(pairing)) if pairing.pending_sync => pairing,
                        _ => return,
                    };
                    // A live client job (WebView recreated) keeps running on its own.
                    let Ok(guard) = state.sync.acquire_client_run() else {
                        return;
                    };
                    let cancel_flag = guard.cancel_flag();
                    if let Err(err) = crate::sync::client::run_lan_sync_client(
                        state.db.clone(),
                        &state.indexer,
                        Some(handle.clone()),
                        pairing.url.clone(),
                        Some(pairing.token.clone()),
                        None,
                        cancel_flag,
                    )
                    .await
                    {
                        log::warn!("[SyncClient] Auto-resume failed: {err}");
                    }
                });
            }

            // Desktop: bring the LAN server back up if the user left it enabled.
            #[cfg(not(target_os = "android"))]
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<AppState>();
                    let (enabled, profile, token, port) = {
                        let settings = match state.settings.lock() {
                            Ok(settings) => settings,
                            Err(_) => return,
                        };
                        (
                            settings.sync_enabled,
                            settings.sync_profile,
                            settings.sync_token.clone(),
                            settings.sync_port,
                        )
                    };
                    if !enabled {
                        return;
                    }
                    let token = if token.trim().is_empty() {
                        let generated = crate::sync::server::generate_sync_token();
                        if let Ok(mut settings) = state.settings.lock() {
                            settings.sync_token = generated.clone();
                            let _ = state.db.save_settings(&settings);
                        }
                        generated
                    } else {
                        token
                    };
                    if let Err(err) = state
                        .sync
                        .start_server(
                            &state.db,
                            profile,
                            lan_now_playing_fn(&state.audio),
                            lan_control_fn(),
                            token,
                            port,
                        )
                        .await
                    {
                        log::warn!("[SyncServer] Auto-start failed: {err}");
                    }
                });
            }

            // A file path passed on the first launch (Windows/Linux file association).
            let initial_files = audio_file_args(
                std::env::args_os()
                    .skip(1)
                    .filter_map(|arg| arg.into_string().ok()),
            );
            queue_open_files(app.handle(), initial_files);

            #[cfg(not(target_os = "android"))]
            setup_tray(app)?;

            #[cfg(not(target_os = "android"))]
            {
                if crate::integrations::updater::is_desktop_updater_configured(app.handle()) {
                    if let Err(err) = app
                        .handle()
                        .plugin(tauri_plugin_updater::Builder::new().build())
                    {
                        log::warn!("[Updater] Failed to register desktop updater plugin: {err}");
                    } else {
                        app.manage(crate::integrations::updater::DesktopUpdaterReady);
                    }
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_directory_entries,
            get_folders,
            add_folder,
            remove_folder,
            index_library,
            analyze_track,
            analyze_library,
            get_track_analysis,
            find_similar_tracks,
            get_job,
            get_tracks,
            get_library_snapshot,
            get_playlists,
            get_playlist_entries,
            create_playlist,
            set_playlist_tracks,
            rename_playlist,
            delete_playlist,
            set_track_rating,
            set_track_love,
            take_pending_open_files,
            record_track_play,
            record_track_skip,
            get_recently_played,
            get_most_played,
            get_loved_tracks,
            play_track,
            pause_playback,
            resume_playback,
            stop_playback,
            seek_playback,
            set_restored_track,
            set_volume,
            preload_next_track,
            get_playback_state,
            get_playback_progress,
            set_audio_meter_enabled,
            get_equalizer,
            set_equalizer,
            list_output_devices,
            get_lyrics,
            local_align_status,
            prepare_local_align,
            cancel_local_align_download,
            remove_local_align_model,
            align_lyrics_local,
            save_lyrics_timing,
            get_artist_info,
            search_autoeq_models,
            get_autoeq_profile,
            import_autoeq_profile,
            extract_accent_color,
            update_discord_presence,
            clear_discord_presence,
            start_lan_sync_server,
            stop_lan_sync_server,
            get_lan_sync_status,
            get_lan_sync_now_playing,
            start_lan_sync_client,
            cancel_lan_sync_client,
            send_lan_sync_control,
            play_on_paired_pc,
            discover_lan_sync_servers,
            save_sync_pairing,
            load_sync_pairing,
            forget_sync_pairing,
            integrations::updater::check_for_updates,
            integrations::updater::install_update,
            get_settings,
            update_settings,
            reveal_in_folder,
            window_minimize,
            window_toggle_maximize,
            window_close,
            update_tray,
            aux_windows::open_floating_player,
            aux_windows::close_floating_player,
            aux_windows::focus_main_window,
            aux_windows::aux_player_control,
            wallpaper_project::install_wallpaper_project,
            wallpaper_project::installed_wallpaper_target,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Ciacco")
        .run(|app, event| {
            #[cfg(not(target_os = "android"))]
            if let tauri::RunEvent::Exit = event {
                if let Some(dir) = APP_DATA_DIR.get() {
                    crate::agent_api::remove_agent_info(dir);
                }
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let tauri::RunEvent::Opened { urls } = event {
                let paths: Vec<String> = urls
                    .into_iter()
                    .filter_map(|url| url.to_file_path().ok())
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
                queue_open_files(app, audio_file_args(paths));
            }
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_directory_entries_sorts_subdirs_skips_hidden_and_files() {
        let base =
            std::env::temp_dir().join(format!("ciacco-folder-picker-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Syncthing").join("Lossless")).unwrap();
        std::fs::create_dir_all(base.join("ambient")).unwrap();
        std::fs::create_dir_all(base.join(".hidden")).unwrap();
        std::fs::write(base.join("track.flac"), b"dummy").unwrap();

        let listing = list_directory_entries_impl(Some(base.to_string_lossy().into_owned()))
            .expect("should list temp directory");

        assert_eq!(listing.current_path, base.to_string_lossy());
        assert!(listing.parent_path.is_some());
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["ambient", "Syncthing"]);

        let nested = list_directory_entries_impl(Some(
            base.join("Syncthing").to_string_lossy().into_owned(),
        ))
        .expect("should list nested directory");
        assert_eq!(nested.entries.len(), 1);
        assert_eq!(nested.entries[0].name, "Lossless");
        assert_eq!(
            nested.parent_path.as_deref(),
            Some(base.to_string_lossy().as_ref())
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn android_parent_path_supports_sd_volumes_and_clamps_to_storage() {
        assert_eq!(android_parent_path(Path::new("/storage")), None);
        assert_eq!(android_parent_path(Path::new("/data/local")), None);
        assert_eq!(
            android_parent_path(Path::new("/storage/emulated/0")),
            Some("/storage".to_string())
        );
        assert_eq!(
            android_parent_path(Path::new("/storage/emulated/0/Music")),
            Some("/storage/emulated/0".to_string())
        );
        assert_eq!(
            android_parent_path(Path::new("/storage/1A2B-3C4D")),
            Some("/storage".to_string())
        );
        assert_eq!(
            android_parent_path(Path::new("/storage/1A2B-3C4D/Music")),
            Some("/storage/1A2B-3C4D".to_string())
        );
    }
}
