//! Incremental music library indexer powered by `walkdir`, `lofty`, and `image`.
//!
//! Optimized for both Android and Desktop:
//! - Parallel tag scanning via `std::thread::scope` (capped at `min(cpus, 6)`).
//! - Skips cover art decoding during tag scan (`ParseOptions::read_cover_art(false)`) and
//!   extracts/resizes artwork once per unique unseen `album_key` using fast `FilterType::Triangle`.
//! - Commits all track upserts, `FolderTrack` links, and `AlbumArtwork` rows in a single
//!   batched SQLite transaction.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::ExtendedColorType;
use lofty::config::ParseOptions;
use lofty::picture::PictureType;
use lofty::prelude::*;
use lofty::probe::Probe;
use walkdir::WalkDir;

use crate::db::schema::{
    compute_album_key, deterministic_artwork_id, format_delimited, is_path_under_folder, safe_path,
    PER_TRACK_ART_PREFIX,
};
use crate::db::{Database, DbError, DbResult};

const SUPPORTED_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "ogg", "opus", "wav", "m4a", "mp4", "aac", "wma",
];

const FOLDER_COVER_CANDIDATES: &[&str] = &[
    "cover.jpg",
    "cover.jpeg",
    "cover.png",
    "cover.webp",
    "folder.jpg",
    "folder.jpeg",
    "folder.png",
    "folder.webp",
    "front.jpg",
    "front.jpeg",
    "front.png",
    "front.webp",
];

const COVER_MAX_DIMENSION: u32 = 360;
/// Sources above this are rejected before decoding: `image` otherwise accepts up to a
/// 512 MiB allocation per artwork worker.
const MAX_COVER_SOURCE_DIMENSION: u32 = 4096;
const COVER_JPEG_QUALITY: u8 = 80;
const MAX_SCAN_THREADS: usize = 6;

#[derive(Debug, Clone)]
pub(crate) struct IndexedTrackData {
    pub folder_id: i64,
    pub path: String,
    pub safe_path: String,
    pub file_name: String,
    pub mime_type: String,
    pub file_size: i64,
    pub bit_rate: i64,
    pub sample_rate: i64,
    pub track_title: String,
    pub artists_delimited: String,
    pub artists_key: String,
    pub genres_delimited: String,
    pub album_title: String,
    pub album_artists_delimited: String,
    pub album_key: String,
    pub audio_hash: Option<String>,
    pub track_number: i64,
    pub track_count: i64,
    pub disc_number: i64,
    pub disc_count: i64,
    pub duration_ms: i64,
    pub year: i64,
    pub has_lyrics: bool,
    pub date_file_created: i64,
    pub date_file_modified: i64,
    pub replay_gain_track_gain: Option<f64>,
    pub replay_gain_track_peak: Option<f64>,
    pub replay_gain_album_gain: Option<f64>,
    pub replay_gain_album_peak: Option<f64>,
}

struct ScanJob {
    path: PathBuf,
    folder_id: i64,
    file_size: i64,
    date_created: i64,
    date_modified: i64,
}

/// Scans configured music folders with `walkdir` and extracts tags/artwork via `lofty`.
#[derive(Default)]
pub struct Indexer;

impl Indexer {
    pub fn new() -> Self {
        Self
    }

    /// Incrementally scans all `ShowInCollection = 1` folders, indexing new/modified tracks,
    /// extracting & caching album artwork, and pruning tracks whose files no longer exist.
    /// Returns the number of newly added or updated tracks.
    pub async fn index_all(&self, db: &Database) -> DbResult<usize> {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || index_all_sync(&db_clone))
            .await
            .map_err(|e| DbError::Message(format!("Indexer task failed: {e}")))?
    }

    /// Synchronous entrypoint for tests and blocking callers.
    pub fn index_all_sync(&self, db: &Database) -> DbResult<usize> {
        index_all_sync(db)
    }
}

fn index_all_sync(db: &Database) -> DbResult<usize> {
    let folders = db.get_folders()?;
    let active_folders: Vec<_> = folders
        .into_iter()
        .filter(|f| f.show_in_collection)
        .collect();

    let existing = db.load_existing_track_index()?;
    let existing_artwork = db.load_existing_album_artwork_keys()?;
    let cover_art_dir = db.cover_art_dir();

    let mut seen_safe_paths: HashSet<String> = HashSet::new();
    let mut unchanged_links: Vec<(i64, i64)> = Vec::new();
    let mut artwork_candidates: Vec<(String, PathBuf)> = Vec::new();
    let mut scan_jobs: Vec<ScanJob> = Vec::new();
    // Folders actually walked may prune unseen tracks; tracks under missing folders or
    // unreadable paths are kept (unplugged drive, revoked permission).
    let mut walked_prefixes: Vec<String> = Vec::new();
    let mut protected_prefixes: Vec<String> = Vec::new();

    // Phase 1: Walk active folders and stat audio files.
    for folder in &active_folders {
        let folder_path = Path::new(&folder.path);
        if !folder_path.exists() {
            log::warn!("[Indexer] Folder does not exist, skipping: {}", folder.path);
            protected_prefixes.push(safe_path(&folder.path));
            continue;
        }
        walked_prefixes.push(safe_path(&folder.path));

        for entry in WalkDir::new(folder_path).follow_links(true) {
            let entry = match entry {
                Ok(e) => e,
                Err(err) => {
                    let failed = err
                        .path()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_else(|| folder.path.clone());
                    log::warn!("[Indexer] Failed to read {failed}: {err}");
                    protected_prefixes.push(safe_path(&failed));
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !is_supported_audio_file(path) {
                continue;
            }

            let Some(path_str) = path.to_str() else {
                log::warn!("[Indexer] Skipping non-UTF-8 path: {}", path.display());
                continue;
            };
            let sp = safe_path(path_str);
            // A path already yielded (nested folder) or a case-differing duplicate shares
            // one SafePath; keep the first deterministically instead of re-scanning it.
            if !seen_safe_paths.insert(sp.clone()) {
                continue;
            }

            let metadata = match fs::metadata(path) {
                Ok(m) => m,
                Err(err) => {
                    log::warn!("[Indexer] Failed to stat {}: {err}", path.display());
                    continue;
                }
            };

            let file_size = metadata.len() as i64;
            let date_modified = system_time_to_millis(metadata.modified().ok());
            let date_created = system_time_to_millis(metadata.created().ok());

            if let Some(existing_entry) = existing.get(&sp) {
                if existing_entry.date_file_modified == date_modified
                    && existing_entry.file_size == file_size
                {
                    unchanged_links.push((folder.id, existing_entry.track_id));
                    let art_key = if existing_entry.album_key.is_empty() {
                        format!("{PER_TRACK_ART_PREFIX}{sp}")
                    } else {
                        existing_entry.album_key.clone()
                    };
                    if !existing_artwork.contains(&art_key) {
                        artwork_candidates.push((art_key, path.to_path_buf()));
                    }
                    continue;
                }
            }

            scan_jobs.push(ScanJob {
                path: path.to_path_buf(),
                folder_id: folder.id,
                file_size,
                date_created,
                date_modified,
            });
        }
    }

    let num_workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, MAX_SCAN_THREADS);
    // Decoding/resizing covers is the memory-heavy phase; phones get two workers
    // so a large library cannot balloon the app while scanning.
    #[cfg(target_os = "android")]
    let artwork_workers = num_workers.min(2);
    #[cfg(not(target_os = "android"))]
    let artwork_workers = num_workers;

    // Phase 2: Parallel tag scanning (without reading cover art bytes on every track).
    let mut scanned_tracks: Vec<IndexedTrackData> = if scan_jobs.is_empty() {
        Vec::new()
    } else if scan_jobs.len() < 4 || num_workers == 1 {
        scan_jobs
            .iter()
            .map(|job| {
                extract_track_metadata(
                    &job.path,
                    job.folder_id,
                    job.file_size,
                    job.date_created,
                    job.date_modified,
                )
            })
            .collect()
    } else {
        let workers = num_workers.min(scan_jobs.len());
        let next_idx = AtomicUsize::new(0);
        let jobs_ref = &scan_jobs;
        let next_idx_ref = &next_idx;

        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                handles.push(scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let idx = next_idx_ref.fetch_add(1, Ordering::Relaxed);
                        if idx >= jobs_ref.len() {
                            break;
                        }
                        let job = &jobs_ref[idx];
                        local.push(extract_track_metadata(
                            &job.path,
                            job.folder_id,
                            job.file_size,
                            job.date_created,
                            job.date_modified,
                        ));
                    }
                    local
                }));
            }

            let mut all = Vec::with_capacity(jobs_ref.len());
            for handle in handles {
                if let Ok(part) = handle.join() {
                    all.extend(part);
                }
            }
            all
        })
    };

    // Phase 3: Deduplicate unseen albums and extract cover art ONCE per unique album_key.
    // Collect several candidate tracks per album: one file may carry no embedded art while
    // its siblings do, and the folder cover (if any) is found from any path in the folder.
    const MAX_ART_CANDIDATES: usize = 4;
    let mut artwork_jobs: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let push_candidate = |map: &mut HashMap<String, Vec<PathBuf>>, key: &str, path: PathBuf| {
        if key.is_empty() || existing_artwork.contains(key) {
            return;
        }
        let list = map.entry(key.to_string()).or_default();
        if list.len() < MAX_ART_CANDIDATES && !list.contains(&path) {
            list.push(path);
        }
    };
    for (album_key, sample_path) in artwork_candidates {
        push_candidate(&mut artwork_jobs, &album_key, sample_path);
    }
    for track in &scanned_tracks {
        // Untagged files have no AlbumKey; key their embedded art by path so singles
        // still get a cover instead of the placeholder.
        let key = if track.album_key.is_empty() {
            format!("{PER_TRACK_ART_PREFIX}{}", track.safe_path)
        } else {
            track.album_key.clone()
        };
        push_candidate(&mut artwork_jobs, &key, PathBuf::from(&track.path));
    }
    let unique_artwork_jobs: Vec<(String, Vec<PathBuf>)> = artwork_jobs.into_iter().collect();

    let new_artworks: Vec<(String, String)> = if unique_artwork_jobs.is_empty() {
        Vec::new()
    } else if unique_artwork_jobs.len() == 1 || artwork_workers == 1 {
        unique_artwork_jobs
            .iter()
            .filter_map(|(album_key, paths)| {
                extract_album_cover(album_key, paths, &cover_art_dir)
                    .map(|artwork_id| (album_key.clone(), artwork_id))
            })
            .collect()
    } else {
        let workers = artwork_workers.min(unique_artwork_jobs.len());
        let next_idx = AtomicUsize::new(0);
        let jobs_ref = &unique_artwork_jobs;
        let next_idx_ref = &next_idx;
        let cover_dir_ref = &cover_art_dir;

        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                handles.push(scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let idx = next_idx_ref.fetch_add(1, Ordering::Relaxed);
                        if idx >= jobs_ref.len() {
                            break;
                        }
                        let (album_key, paths) = &jobs_ref[idx];
                        if let Some(artwork_id) =
                            extract_album_cover(album_key, paths, cover_dir_ref)
                        {
                            local.push((album_key.clone(), artwork_id));
                        }
                    }
                    local
                }));
            }

            let mut all = Vec::new();
            for handle in handles {
                if let Ok(part) = handle.join() {
                    all.extend(part);
                }
            }
            all
        })
    };

    // A folder removed while the scan ran must not get its tracks/links resurrected
    // (FolderTrack has no foreign key): re-read the live IDs and drop stale entries.
    let live_folder_ids: HashSet<i64> = db.get_folders()?.into_iter().map(|f| f.id).collect();
    scanned_tracks.retain(|track| live_folder_ids.contains(&track.folder_id));
    unchanged_links.retain(|(folder_id, _)| live_folder_ids.contains(folder_id));

    // Phase 4: Commit all track upserts, folder links, and album artwork in ONE transaction.
    let indexed_count =
        db.commit_indexed_batch(&scanned_tracks, &unchanged_links, &new_artworks)?;

    // Phase 5: Remove missing files that belong to scanned folders (or no longer exist on disk).
    let mut to_remove: Vec<(i64, String, String)> = Vec::new();
    for (sp, entry) in &existing {
        if seen_safe_paths.contains(sp) {
            continue;
        }
        if protected_prefixes
            .iter()
            .any(|prefix| is_path_under_folder(sp, prefix))
        {
            continue;
        }
        let in_walked_folder = walked_prefixes
            .iter()
            .any(|prefix| is_path_under_folder(sp, prefix));
        if in_walked_folder || !Path::new(&entry.path).exists() {
            to_remove.push((entry.track_id, entry.path.clone(), sp.clone()));
        }
    }

    if !to_remove.is_empty() {
        db.remove_missing_tracks(&to_remove)?;
    }

    log::info!(
        "[Indexer] Completed scan: {} indexed/updated, {} artworks cached, {} removed",
        indexed_count,
        new_artworks.len(),
        to_remove.len()
    );
    Ok(indexed_count)
}

pub fn is_supported_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_lowercase();
            SUPPORTED_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

fn mime_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .as_deref()
    {
        Some("flac") => "audio/flac",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        Some("opus") => "audio/opus",
        Some("wav") => "audio/wav",
        Some("m4a") | Some("mp4") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("wma") => "audio/x-ms-wma",
        _ => "application/octet-stream",
    }
}

fn extract_track_metadata(
    path: &Path,
    folder_id: i64,
    file_size: i64,
    date_file_created: i64,
    date_file_modified: i64,
) -> IndexedTrackData {
    let path_str = path.to_string_lossy().to_string();
    let sp = safe_path(&path_str);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let fallback_title = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or(&file_name)
        .to_string();
    let mime_type = mime_type_for_path(path).to_string();

    let mut track_title = fallback_title;
    let mut artists: Vec<String> = Vec::new();
    let mut album_title = String::new();
    let mut album_artists: Vec<String> = Vec::new();
    let mut genres: Vec<String> = Vec::new();
    let mut track_number: i64 = 0;
    let mut track_count: i64 = 0;
    let mut disc_number: i64 = 0;
    let mut disc_count: i64 = 0;
    let mut duration_ms: i64 = 0;
    let mut year: i64 = 0;
    let mut bit_rate: i64 = 0;
    let mut sample_rate: i64 = 0;
    let mut has_lyrics = has_adjacent_lrc(path);
    let mut rg_track_gain: Option<f64> = None;
    let mut rg_track_peak: Option<f64> = None;
    let mut rg_album_gain: Option<f64> = None;
    let mut rg_album_peak: Option<f64> = None;

    let parse_opts = ParseOptions::new()
        .read_properties(true)
        .read_cover_art(false);

    let read_result = Probe::open(path)
        .map_err(|e| e.to_string())
        .and_then(|probe| probe.options(parse_opts).read().map_err(|e| e.to_string()));

    match read_result {
        Ok(tagged_file) => {
            let props = tagged_file.properties();
            duration_ms = props.duration().as_millis() as i64;
            bit_rate = props.audio_bitrate().unwrap_or(0) as i64;
            sample_rate = props.sample_rate().unwrap_or(0) as i64;

            if let Some(tag) = tagged_file
                .primary_tag()
                .or_else(|| tagged_file.first_tag())
            {
                if let Some(t) = tag.title() {
                    let trimmed = t.trim();
                    if !trimmed.is_empty() {
                        track_title = trimmed.to_string();
                    }
                }
                if let Some(a) = tag.album() {
                    album_title = a.trim().to_string();
                }

                artists = collect_tag_values(tag.get_strings(&ItemKey::TrackArtist));
                album_artists = collect_tag_values(tag.get_strings(&ItemKey::AlbumArtist));
                genres = collect_tag_values(tag.get_strings(&ItemKey::Genre));

                track_number = tag.track().unwrap_or(0) as i64;
                track_count = tag.track_total().unwrap_or(0) as i64;
                disc_number = tag.disk().unwrap_or(0) as i64;
                disc_count = tag.disk_total().unwrap_or(0) as i64;
                year = tag.year().unwrap_or(0) as i64;

                if !has_lyrics {
                    has_lyrics = tag
                        .get_string(&ItemKey::Lyrics)
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false);
                }

                rg_track_gain = parse_replay_gain(tag.get_string(&ItemKey::ReplayGainTrackGain));
                rg_track_peak = parse_replay_gain(tag.get_string(&ItemKey::ReplayGainTrackPeak));
                rg_album_gain = parse_replay_gain(tag.get_string(&ItemKey::ReplayGainAlbumGain));
                rg_album_peak = parse_replay_gain(tag.get_string(&ItemKey::ReplayGainAlbumPeak));
            }
        }
        Err(err) => {
            log::debug!(
                "[Indexer] lofty could not parse tags for {} (using filename fallback): {err}",
                path.display()
            );
        }
    }

    let album_key = compute_album_key(&album_title, &album_artists, &artists);
    let artists_delimited = format_delimited(&artists);
    let artists_key = artists_delimited.to_lowercase();
    let album_artists_delimited = format_delimited(&album_artists);
    let genres_delimited = format_delimited(&genres);

    IndexedTrackData {
        folder_id,
        path: path_str,
        safe_path: sp,
        file_name,
        mime_type,
        file_size,
        bit_rate,
        sample_rate,
        track_title,
        artists_delimited,
        artists_key,
        genres_delimited,
        album_title,
        album_artists_delimited,
        album_key,
        audio_hash: super::audio_hash_for_path(path),
        track_number,
        track_count,
        disc_number,
        disc_count,
        duration_ms,
        year,
        has_lyrics,
        date_file_created,
        date_file_modified,
        replay_gain_track_gain: rg_track_gain,
        replay_gain_track_peak: rg_track_peak,
        replay_gain_album_gain: rg_album_gain,
        replay_gain_album_peak: rg_album_peak,
    }
}

fn collect_tag_values<'a>(iter: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in iter {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if seen.insert(trimmed.to_lowercase()) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

fn parse_replay_gain(raw: Option<&str>) -> Option<f64> {
    let s = raw?.trim();
    let cleaned = s
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim_end_matches("DB")
        .trim();
    cleaned.parse::<f64>().ok()
}

fn has_adjacent_lrc(audio_path: &Path) -> bool {
    let lrc_path = audio_path.with_extension("lrc");
    lrc_path.exists()
}

/// Tries every candidate track of an album until one yields embedded art, then falls
/// back to the folder cover next to the first existing candidate.
fn extract_album_cover(album_key: &str, paths: &[PathBuf], cover_art_dir: &Path) -> Option<String> {
    for path in paths {
        if let Some(bytes) = read_embedded_art_from_file(path) {
            if let Some(id) = save_cover_bytes(&bytes, album_key, cover_art_dir) {
                return Some(id);
            }
        }
    }
    let mut checked_parents: HashSet<&Path> = HashSet::new();
    for path in paths {
        let Some(parent) = path.parent() else {
            continue;
        };
        // Sibling tracks share a directory: list it once per album, not once per candidate.
        if !checked_parents.insert(parent) {
            continue;
        }
        if let Some(folder_cover) = find_folder_cover(path) {
            if let Ok(bytes) = fs::read(&folder_cover) {
                if let Some(id) = save_cover_bytes(&bytes, album_key, cover_art_dir) {
                    return Some(id);
                }
            }
        }
    }
    None
}

/// Extracts embedded cover art (or folder cover art `cover.jpg`/`folder.jpg`/`front.jpg`),
/// resizes to max 360px JPEG (quality 80) using fast `FilterType::Triangle`, writes
/// `<cover_art_dir>/<ArtworkID>.jpg`, and returns `<ArtworkID>`.
#[cfg(test)]
pub(crate) fn extract_and_save_cover_art(
    audio_path: &Path,
    album_key: &str,
    cover_art_dir: &Path,
    embedded_bytes: Option<&[u8]>,
) -> Option<String> {
    let raw_bytes: Vec<u8> = if let Some(bytes) = embedded_bytes {
        bytes.to_vec()
    } else if let Some(bytes) = read_embedded_art_from_file(audio_path) {
        bytes
    } else {
        let folder_cover = find_folder_cover(audio_path)?;
        fs::read(folder_cover).ok()?
    };

    save_cover_bytes(&raw_bytes, album_key, cover_art_dir)
}

static COVER_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Resizes raw image bytes to a JPEG under `<cover_art_dir>/<ArtworkID>.jpg`.
fn save_cover_bytes(raw_bytes: &[u8], album_key: &str, cover_art_dir: &Path) -> Option<String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(raw_bytes))
        .with_guessed_format()
        .ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width > MAX_COVER_SOURCE_DIMENSION || height > MAX_COVER_SOURCE_DIMENSION {
        log::warn!(
            "[Indexer] Skipping oversized cover art {width}x{height} for album '{album_key}'"
        );
        return None;
    }
    let decoded = image::load_from_memory(raw_bytes).ok()?;
    let resized = if decoded.width() > COVER_MAX_DIMENSION || decoded.height() > COVER_MAX_DIMENSION
    {
        decoded.resize(
            COVER_MAX_DIMENSION,
            COVER_MAX_DIMENSION,
            FilterType::Triangle,
        )
    } else {
        decoded
    };
    let rgb = resized.to_rgb8();

    let mut jpeg_buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, COVER_JPEG_QUALITY);
    encoder
        .encode(&rgb, rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
        .ok()?;

    fs::create_dir_all(cover_art_dir).ok()?;
    let artwork_id = deterministic_artwork_id("album", album_key);
    let out_path = cover_art_dir.join(format!("{artwork_id}.jpg"));
    // Write-then-rename with a per-write temp name so concurrent scans of case-differing
    // albums cannot race on the same `.tmp` file.
    let tmp_path = cover_art_dir.join(format!(
        "{artwork_id}.{}.jpg.tmp",
        COVER_TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&tmp_path, &jpeg_buf).ok()?;
    if fs::rename(&tmp_path, &out_path).is_err() {
        let _ = fs::remove_file(&tmp_path);
        return None;
    }

    Some(artwork_id)
}

fn read_embedded_art_from_file(audio_path: &Path) -> Option<Vec<u8>> {
    let parse_opts = ParseOptions::new()
        .read_properties(false)
        .read_cover_art(true);
    let tagged = Probe::open(audio_path)
        .ok()?
        .options(parse_opts)
        .read()
        .ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag
        .pictures()
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first())?;
    if pic.data().is_empty() {
        None
    } else {
        Some(pic.data().to_vec())
    }
}

fn find_folder_cover(audio_path: &Path) -> Option<PathBuf> {
    let parent = audio_path.parent()?;
    let entries = fs::read_dir(parent).ok()?;
    let mut lower_map: HashMap<String, PathBuf> = HashMap::new();
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                lower_map.insert(name.to_lowercase(), p);
            }
        }
    }
    for candidate in FOLDER_COVER_CANDIDATES {
        if let Some(found) = lower_map.get(*candidate) {
            return Some(found.clone());
        }
    }
    None
}

fn system_time_to_millis(time: Option<SystemTime>) -> i64 {
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
