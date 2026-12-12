//! `.m3u` / `.m3u8` playlist management in `<Music>/Ciacco/Playlists`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use walkdir::WalkDir;

use crate::db::schema::{is_path_under_folder, safe_path, trim_trailing_path_separators};
use crate::db::{DbError, DbResult};
use crate::models::{CustomPlaylist, Playlist};

const PLAYLIST_EXTENSIONS: &[&str] = &["m3u", "m3u8"];
/// App-managed playlists live in their own subfolder so scanned library playlists stay read-only.
const CUSTOM_PLAYLIST_DIR: &str = "Ciacco";
/// The atomic rewrite swaps in a new file, so the creation time must live in the content.
const CREATED_MARKER: &str = "#CIACCO-CREATED:";
const LEGACY_CREATED_MARKER: &str = "#DAFHI-CREATED:";
static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Resolves the default playlists directory (`<Music>/Ciacco/Playlists`).
/// Android scoped storage cannot write there, so playlists stay app-private.
pub fn default_playlists_dir(app_data_dir: &Path) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        app_data_dir.join("Playlists")
    }
    #[cfg(not(target_os = "android"))]
    {
        if let Some(music_dir) = dirs::audio_dir() {
            music_dir.join("Ciacco").join("Playlists")
        } else {
            app_data_dir.join("Playlists")
        }
    }
}

/// Resolves the folder where the app writes its own editable playlists.
pub(crate) fn custom_playlists_dir(playlists_dir: &Path) -> PathBuf {
    playlists_dir.join(CUSTOM_PLAYLIST_DIR)
}

/// Scans `playlists_dir` for `.m3u` / `.m3u8` files (including nested playlist folders).
/// The app-managed subfolder is excluded: those playlists are edited, not scanned.
pub fn list_playlists(playlists_dir: &Path) -> DbResult<Vec<Playlist>> {
    if !playlists_dir.exists() {
        return Ok(Vec::new());
    }

    let custom_dir = custom_playlists_dir(playlists_dir);
    let custom_dir_str = custom_dir.to_string_lossy().to_string();
    let mut playlists = Vec::new();
    for entry in WalkDir::new(playlists_dir)
        .follow_links(true)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_playlist_file(path) || is_path_under_folder(&path.to_string_lossy(), &custom_dir_str)
        {
            continue;
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled")
            .to_string();

        let folder_name = path
            .parent()
            .and_then(|parent| parent.strip_prefix(playlists_dir).ok())
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();

        let track_paths = read_playlist_entries(path).unwrap_or_default();

        playlists.push(Playlist {
            name,
            path: path.to_string_lossy().to_string(),
            folder_name,
            track_count: track_paths.len() as u32,
        });
    }

    playlists.sort_by_cached_key(|p| (p.folder_name.to_lowercase(), p.name.to_lowercase()));

    Ok(playlists)
}

fn resolve_playlist_track(parent_dir: &Path, line: &str) -> String {
    let candidate = Path::new(line);
    if candidate.is_absolute() {
        candidate.to_string_lossy().to_string()
    } else {
        parent_dir.join(candidate).to_string_lossy().to_string()
    }
}

/// Reads all track file paths from an `.m3u` or `.m3u8` file, resolving relative paths
/// against the playlist file's parent directory.
pub fn read_playlist_entries(playlist_path: &Path) -> DbResult<Vec<String>> {
    if !playlist_path.exists() {
        return Err(DbError::Message(format!(
            "Playlist not found: {}",
            playlist_path.display()
        )));
    }

    // Read bytes and decode lossily so ANSI/Windows-1252 playlists still list their tracks.
    let bytes = fs::read(playlist_path)?;
    let content = String::from_utf8_lossy(&bytes);
    let parent_dir = playlist_path.parent().unwrap_or_else(|| Path::new("."));
    let mut tracks = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        tracks.push(resolve_playlist_track(parent_dir, line));
    }

    Ok(tracks)
}

pub(crate) fn is_playlist_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_lowercase();
            PLAYLIST_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

// --- App-managed custom playlists ---

pub fn list_custom_playlists(playlists_dir: &Path) -> DbResult<Vec<CustomPlaylist>> {
    let dir = custom_playlists_dir(playlists_dir);
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut playlists = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || !is_playlist_file(&path) {
            continue;
        }
        playlists.push(custom_playlist_from_file(&path));
    }

    // Newest first, matching the order the UI prepends newly created lists in.
    playlists.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(playlists)
}

pub fn create_custom_playlist(
    playlists_dir: &Path,
    name: &str,
    track_paths: &[String],
    created_at: Option<i64>,
) -> DbResult<CustomPlaylist> {
    let clean = sanitize_playlist_name(name)
        .ok_or_else(|| DbError::Message("Nombre de lista inválido".to_string()))?;
    let dir = custom_playlists_dir(playlists_dir);
    fs::create_dir_all(&dir)?;
    let path = unique_playlist_path(&dir, &clean);
    write_playlist_file(&path, &dedupe_paths(track_paths), created_at)?;
    Ok(custom_playlist_from_file(&path))
}

pub fn set_custom_playlist_tracks(
    playlists_dir: &Path,
    path: &str,
    track_paths: &[String],
) -> DbResult<()> {
    let file = validate_custom_playlist_path(playlists_dir, path)?;
    write_playlist_file(&file, &dedupe_paths(track_paths), None)
}

pub fn rename_custom_playlist(
    playlists_dir: &Path,
    path: &str,
    name: &str,
) -> DbResult<CustomPlaylist> {
    let file = validate_custom_playlist_path(playlists_dir, path)?;
    let clean = sanitize_playlist_name(name)
        .ok_or_else(|| DbError::Message("Nombre de lista inválido".to_string()))?;
    let dir = custom_playlists_dir(playlists_dir);
    let direct = dir.join(format!("{clean}.m3u8"));
    // A case-only rename resolves to the file itself; that is not a name collision.
    let target = if is_same_file(&direct, &file) {
        direct
    } else {
        unique_playlist_path(&dir, &clean)
    };
    if target != file {
        fs::rename(&file, &target)?;
    }
    Ok(custom_playlist_from_file(&target))
}

pub fn delete_custom_playlist(playlists_dir: &Path, path: &str) -> DbResult<()> {
    let file = validate_custom_playlist_path(playlists_dir, path)?;
    match fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

fn custom_playlist_from_file(path: &Path) -> CustomPlaylist {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Lista")
        .to_string();
    let structure = read_playlist_structure(path);
    let created_at = header_created_at(&structure.header)
        .or_else(|| file_created_at(path))
        .unwrap_or(0);
    CustomPlaylist {
        name,
        path: path.to_string_lossy().to_string(),
        track_paths: structure.tracks,
        created_at,
    }
}

/// Only files directly inside the app-managed subfolder may be rewritten or deleted.
fn validate_custom_playlist_path(playlists_dir: &Path, path: &str) -> DbResult<PathBuf> {
    let file = PathBuf::from(trim_trailing_path_separators(path));
    let dir = custom_playlists_dir(playlists_dir);
    let direct_child = file
        .parent()
        .map(|parent| safe_path(&parent.to_string_lossy()))
        == Some(safe_path(&dir.to_string_lossy()));
    if !direct_child || !is_playlist_file(&file) {
        return Err(DbError::Message(format!("Not a custom playlist: {path}")));
    }
    Ok(file)
}

/// Keeps names usable as file names on Windows and Android, falling back to `None`
/// when nothing safe is left.
fn sanitize_playlist_name(name: &str) -> Option<String> {
    let mut clean: String = name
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
    let clean = clean.trim();
    if clean.is_empty() || clean == "." || clean == ".." {
        return None;
    }

    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED
        .iter()
        .any(|reserved| clean.eq_ignore_ascii_case(reserved))
    {
        Some(format!("_{clean}"))
    } else {
        Some(clean.to_string())
    }
}

fn unique_playlist_path(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{name}.m3u8"));
    let mut counter = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{name} ({counter}).m3u8"));
        counter += 1;
    }
    candidate
}

fn dedupe_paths(track_paths: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    track_paths
        .iter()
        .map(|path| path.trim().to_string())
        .filter(|path| {
            !path.is_empty()
                && !path.contains('\n')
                && !path.contains('\r')
                && seen.insert(path.clone())
        })
        .collect()
}

/// Atomic `.m3u8` write. Header comments, the creation stamp and each track's
/// `#EXTINF` line survive a rewrite; comments placed between tracks are dropped.
fn write_playlist_file(
    path: &Path,
    track_paths: &[String],
    created_at: Option<i64>,
) -> DbResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let structure = read_playlist_structure(path);
    let created_at = header_created_at(&structure.header)
        .or(created_at)
        .or_else(|| file_created_at(path))
        .unwrap_or_else(now_ms);
    let mut content = String::from("#EXTM3U\n");
    content.push_str(&format!("{CREATED_MARKER}{created_at}\n"));
    for comment in structure.header {
        if comment.eq_ignore_ascii_case("#EXTM3U")
            || comment.starts_with(CREATED_MARKER)
            || comment.starts_with(LEGACY_CREATED_MARKER)
        {
            continue;
        }
        content.push_str(&comment);
        content.push('\n');
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for track in track_paths {
        if let Some(lines) = structure.extinf_by_track.get(&track_key(parent, track)) {
            for line in lines {
                content.push_str(line);
                content.push('\n');
            }
        }
        content.push_str(track);
        content.push('\n');
    }

    // Same-directory temp file, then rename: a crash never leaves a half-written playlist.
    // A unique temp name keeps two queued writes from clobbering each other.
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("playlist.m3u8");
    let tmp = path.with_file_name(format!(
        "{file_name}.{}.tmp",
        TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Default)]
struct PlaylistStructure {
    header: Vec<String>,
    extinf_by_track: HashMap<String, Vec<String>>,
    tracks: Vec<String>,
}

/// Returns the header comments, per-track `#EXTINF` blocks, and resolved track paths in one read.
fn read_playlist_structure(path: &Path) -> PlaylistStructure {
    let mut out = PlaylistStructure::default();
    let Ok(bytes) = fs::read(path) else {
        return out;
    };
    let content = String::from_utf8_lossy(&bytes);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut pending_extinf: Vec<String> = Vec::new();
    let mut seen_track = false;

    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            if comment.to_ascii_uppercase().starts_with("EXTINF") {
                pending_extinf.push(line.to_string());
            } else if !seen_track {
                out.header.push(line.to_string());
            }
            continue;
        }
        seen_track = true;
        out.tracks.push(resolve_playlist_track(parent, line));
        out.extinf_by_track
            .insert(track_key(parent, line), std::mem::take(&mut pending_extinf));
    }

    out
}

fn track_key(parent: &Path, track: &str) -> String {
    let candidate = Path::new(track);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        parent.join(candidate)
    };
    safe_path(&resolved.to_string_lossy())
}

/// `canonicalize` resolves NTFS case folding, so a case-only rename maps to the same file.
fn is_same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn header_created_at(header: &[String]) -> Option<i64> {
    header.iter().find_map(|line| {
        line.strip_prefix(CREATED_MARKER)
            .or_else(|| line.strip_prefix(LEGACY_CREATED_MARKER))
            .and_then(|value| value.trim().parse::<i64>().ok())
    })
}

fn file_created_at(path: &Path) -> Option<i64> {
    fs::metadata(path)
        .and_then(|meta| meta.created().or_else(|_| meta.modified()))
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|age| age.as_millis() as i64)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|age| age.as_millis() as i64)
        .unwrap_or(0)
}
