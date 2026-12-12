//! SQLite database and audio file indexer module (owned by `db-indexer` worker).
//!
//! 100% compatible with the legacy schema (Migrations 1–14, `PRAGMA user_version = 14`).

pub mod indexer;
pub mod playlists;
pub mod schema;
pub mod settings;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;

use crate::db::indexer::IndexedTrackData;
use crate::db::playlists::default_playlists_dir;
use crate::db::schema::{
    canonicalize_clean, initialize_database, is_path_under_folder, parse_delimited, safe_path,
    trim_trailing_path_separators, PER_TRACK_ART_PREFIX,
};
use crate::models::{
    Album, AppSettings, Artist, CustomPlaylist, Folder, Genre, LibrarySnapshot, Playlist,
    SimilarTrack, SyncTrackStats, Track, TrackAnalysis,
};

pub use crate::db::indexer::Indexer;

/// Partial SHA-256 (first + last 64 KiB + length) used as the path-independent
/// identity for a recording: a folder rename keeps the same hash.
pub(crate) fn audio_hash_for_path(path: &Path) -> Option<String> {
    crate::sync::manifest::compute_partial_sha256(path).ok()
}

/// Lyrics persisted in the app-private store (Android cannot write a `.lrc`
/// beside `/Music`, and synced tracks keep their identity across renames).
#[derive(Debug, Clone)]
pub struct StoredLyrics {
    pub lrc: String,
    pub source: String,
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database error: {0}")]
    Message(String),
}

pub type DbResult<T> = Result<T, DbError>;

#[derive(Debug, Clone)]
pub(crate) struct ExistingTrackIndex {
    pub track_id: i64,
    pub path: String,
    pub date_file_modified: i64,
    pub file_size: i64,
    pub album_key: String,
}

/// Resolves the Ciacco application data directory:
/// - Windows: `%APPDATA%\Ciacco`
/// - Linux:   `$XDG_CONFIG_HOME/Ciacco` (fallback `~/.config/Ciacco`)
/// - Android: Tauri `app.path().app_data_dir()` is preferred via `Database::open_at`
pub fn default_app_data_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Ciacco")
}

/// Old on-disk names, kept only to migrate existing installs; never used for new data.
/// Legacy directories are read/copied, never moved or deleted.
const LEGACY_APP_DIR: &str = "Dopamine";
const LEGACY_DB_FILE: &str = "Dopamine.db";
const LEGACY_DAFHI_APP_DIR: &str = "Dafhi";
const LEGACY_DAFHI_DB_FILE: &str = "Dafhi.db";
const DB_FILE: &str = "Ciacco.db";

/// One-time copy from legacy (`Dafhi` or `Dopamine`) directory/file names into the `Ciacco` layout.
/// A no-op once `Ciacco.db` exists (and playlist migration is a no-op once `<Music>/Ciacco/Playlists`
/// exists without a legacy `Dafhi` custom subfolder).
pub fn migrate_legacy_layout(app_data_dir: &Path) {
    migrate_legacy_layout_with_music(app_data_dir, default_music_dir().as_deref());
}

fn copy_sqlite_snapshot(
    legacy_db: &Path,
    new_db: &Path,
    legacy_dir: &Path,
    legacy_db_file: &str,
    app_data_dir: &Path,
) -> bool {
    // A consistent snapshot even if the legacy app is running and writing its WAL.
    let snapshot =
        Connection::open_with_flags(legacy_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| {
                conn.execute("VACUUM INTO ?1", [new_db.to_string_lossy().as_ref()])?;
                Ok(())
            });
    if snapshot.is_ok() {
        return true;
    }
    if fs::copy(legacy_db, new_db).is_err() {
        return false;
    }
    // A rollback journal is part of the snapshot too; skipping it can copy a torn DB.
    for suffix in ["-wal", "-shm", "-journal"] {
        let src = legacy_dir.join(format!("{legacy_db_file}{suffix}"));
        if src.exists() {
            let _ = fs::copy(src, app_data_dir.join(format!("{DB_FILE}{suffix}")));
        }
    }
    true
}

/// True when the file starts with SQLite's 16-byte header.
fn looks_like_sqlite_file(path: &Path) -> bool {
    use std::io::Read;
    let mut header = [0u8; 16];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map(|_| header == *b"SQLite format 3\0")
        .unwrap_or(false)
}

/// True when SQLite can open the file and `PRAGMA quick_check` reports it healthy.
fn sqlite_snapshot_is_usable(path: &Path) -> bool {
    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|conn| conn.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0)))
        .map(|result| result.eq_ignore_ascii_case("ok"))
        .unwrap_or(false)
}

fn migrate_app_data_from_dir(legacy_dir: &Path, legacy_db_file: &str, app_data_dir: &Path) -> bool {
    let legacy_db = legacy_dir.join(legacy_db_file);
    if !legacy_db.is_file() {
        return false;
    }
    let _ = fs::create_dir_all(app_data_dir);
    let new_db = app_data_dir.join(DB_FILE);
    // A previous attempt may have left a partial snapshot behind.
    let _ = fs::remove_file(&new_db);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(app_data_dir.join(format!("{DB_FILE}{suffix}")));
    }

    // Never report a failed or corrupt copy as migrated: startup would then open the
    // broken file and panic on every launch.
    if !copy_sqlite_snapshot(
        &legacy_db,
        &new_db,
        legacy_dir,
        legacy_db_file,
        app_data_dir,
    ) || (looks_like_sqlite_file(&new_db) && !sqlite_snapshot_is_usable(&new_db))
    {
        log::warn!(
            "[Database] Legacy migration from '{}' failed; starting with a fresh database",
            legacy_db.display()
        );
        let _ = fs::remove_file(&new_db);
        for suffix in ["-wal", "-shm", "-journal"] {
            let _ = fs::remove_file(app_data_dir.join(format!("{DB_FILE}{suffix}")));
        }
        return false;
    }

    if legacy_dir != app_data_dir {
        let dest_settings = app_data_dir.join("v2-settings.json");
        if !dest_settings.exists() {
            let _ = fs::copy(legacy_dir.join("v2-settings.json"), dest_settings);
        }
        for folder in ["CoverArt", "ArtistArt", "AutoEq"] {
            copy_dir(
                &legacy_dir.join("Cache").join(folder),
                &app_data_dir.join("Cache").join(folder),
            );
        }
        let legacy_artist_cache = legacy_dir.join("Cache").join("artist-info-cache.json");
        let dest_artist_cache = app_data_dir.join("Cache").join("artist-info-cache.json");
        if legacy_artist_cache.is_file() && !dest_artist_cache.exists() {
            let _ = fs::create_dir_all(app_data_dir.join("Cache"));
            let _ = fs::copy(legacy_artist_cache, dest_artist_cache);
        }
    }
    true
}

fn migrate_custom_playlist_subdir(playlists_dir: &Path) {
    let legacy_custom = playlists_dir.join(LEGACY_DAFHI_APP_DIR);
    let new_custom = playlists_dir.join("Ciacco");
    if !legacy_custom.is_dir() {
        return;
    }
    if !new_custom.exists() {
        if fs::rename(&legacy_custom, &new_custom).is_err() {
            copy_dir_missing(&legacy_custom, &new_custom);
            let _ = fs::remove_dir_all(&legacy_custom);
        }
        return;
    }
    copy_dir_missing(&legacy_custom, &new_custom);
    let _ = fs::remove_dir_all(&legacy_custom);
}

fn dir_has_files(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if dir_has_files(&path) {
                return true;
            }
        } else {
            return true;
        }
    }
    false
}

fn migrate_legacy_layout_with_music(app_data_dir: &Path, music_dir: Option<&Path>) {
    let ciacco_db_existed = app_data_dir.join(DB_FILE).exists();
    if !ciacco_db_existed {
        // Android keeps the same package identifier (`com.dbqp01.dafhi`), so `Dafhi.db` may
        // already sit directly inside `app_data_dir`; check in-place before sibling folders.
        let migrated_in_place =
            migrate_app_data_from_dir(app_data_dir, LEGACY_DAFHI_DB_FILE, app_data_dir);
        if !migrated_in_place {
            if let Some(parent) = app_data_dir.parent() {
                if !migrate_app_data_from_dir(
                    &parent.join(LEGACY_DAFHI_APP_DIR),
                    LEGACY_DAFHI_DB_FILE,
                    app_data_dir,
                ) {
                    migrate_app_data_from_dir(
                        &parent.join(LEGACY_APP_DIR),
                        LEGACY_DB_FILE,
                        app_data_dir,
                    );
                }
            }
        }
    }

    if let Some(music_dir) = music_dir {
        let new_playlists = music_dir.join("Ciacco").join("Playlists");
        if !ciacco_db_existed || !dir_has_files(&new_playlists) {
            let dafhi_playlists = music_dir.join(LEGACY_DAFHI_APP_DIR).join("Playlists");
            let dopamine_playlists = music_dir.join(LEGACY_APP_DIR).join("Playlists");
            if dafhi_playlists.is_dir() {
                copy_dir_missing(&dafhi_playlists, &new_playlists);
            } else if dopamine_playlists.is_dir() {
                copy_dir_missing(&dopamine_playlists, &new_playlists);
            }
        }
        migrate_custom_playlist_subdir(&new_playlists);
    }

    migrate_custom_playlist_subdir(&app_data_dir.join("Playlists"));
}

fn copy_dir(from: &Path, to: &Path) {
    if !from.is_dir() {
        return;
    }
    let _ = fs::create_dir_all(to);
    if let Ok(entries) = fs::read_dir(from) {
        for entry in entries.flatten() {
            let dest = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_dir(&entry.path(), &dest);
            } else {
                let _ = fs::copy(entry.path(), dest);
            }
        }
    }
}

/// Copies files and subdirectories from `from` into `to` without overwriting existing files.
fn copy_dir_missing(from: &Path, to: &Path) {
    if !from.is_dir() {
        return;
    }
    let _ = fs::create_dir_all(to);
    if let Ok(entries) = fs::read_dir(from) {
        for entry in entries.flatten() {
            let dest = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_dir_missing(&entry.path(), &dest);
            } else if !dest.exists() {
                let _ = fs::copy(entry.path(), dest);
            }
        }
    }
}

/// Resolves the default user music folder, checking `/storage/emulated/0/Music` on Android
/// when `dirs::audio_dir()` returns `None`.
pub fn default_music_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        dirs::audio_dir().or_else(|| {
            let candidate = PathBuf::from("/storage/emulated/0/Music");
            candidate.exists().then_some(candidate)
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        dirs::audio_dir()
    }
}

pub(crate) fn cover_art_filename(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png") {
        id.to_string()
    } else {
        format!("{id}.jpg")
    }
}

const TRACK_SELECT_SQL: &str = "SELECT
    t.TrackID,
    COALESCE(t.Path, ''),
    COALESCE(t.FileName, ''),
    COALESCE(t.TrackTitle, ''),
    t.Artists,
    COALESCE(t.AlbumTitle, ''),
    t.AlbumArtists,
    COALESCE(t.AlbumKey, ''),
    t.Genres,
    COALESCE(t.TrackNumber, 0),
    COALESCE(t.TrackCount, 0),
    COALESCE(t.DiscNumber, 0),
    COALESCE(t.DiscCount, 0),
    COALESCE(t.Duration, 0),
    COALESCE(t.Year, 0),
    COALESCE(t.BitRate, 0),
    COALESCE(t.SampleRate, 0),
    COALESCE(t.FileSize, 0),
    COALESCE(t.MimeType, ''),
    COALESCE(t.NewRating, COALESCE(t.Rating, 0) * 2),
    COALESCE(t.Love, 0),
    COALESCE(t.PlayCount, 0),
    COALESCE(t.SkipCount, 0),
    COALESCE(t.DateAdded, 0),
    COALESCE(t.DateLastPlayed, 0),
    COALESCE(t.HasLyrics, 0),
    (SELECT aa.ArtworkID FROM AlbumArtwork aa WHERE aa.AlbumKey = CASE WHEN COALESCE(t.AlbumKey, '') = '' THEN '!track!' || COALESCE(t.SafePath, '') ELSE t.AlbumKey END LIMIT 1),
    t.ReplayGainTrackGain,
    t.ReplayGainTrackPeak,
    t.ReplayGainAlbumGain,
    t.ReplayGainAlbumPeak
 FROM Track t";

const ANALYSIS_COLUMNS: &str = "a.AudioHash, a.TrackPath, a.FileSize, a.FileMtime, a.Bpm,
    a.KeyRoot, a.Mode, a.Energy, a.Arousal, a.Valence, a.MoodLabel, a.MoodSource,
    a.MoodConfidence, a.FeaturesJson, a.Sampled, a.AnalyzerVersion, a.AnalyzedAt";

/// Manages the SQLite `Ciacco.db` connection, queries, playlists, and v2
/// settings JSON.
#[derive(Clone)]
pub struct Database {
    app_data_dir: PathBuf,
    playlists_dir: PathBuf,
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Opens `<app_data_dir>/Ciacco.db` with default playlists dir.
    pub fn open_at(app_data_dir: PathBuf) -> DbResult<Self> {
        let playlists_dir = default_playlists_dir(&app_data_dir);
        Self::open_at_with_playlists(app_data_dir, playlists_dir)
    }

    /// Opens `<app_data_dir>/Ciacco.db` with an explicit playlists directory.
    pub fn open_at_with_playlists(app_data_dir: PathBuf, playlists_dir: PathBuf) -> DbResult<Self> {
        fs::create_dir_all(&app_data_dir)?;
        let db_path = app_data_dir.join(DB_FILE);
        let conn = Connection::open(&db_path)?;
        initialize_database(&conn)?;
        Ok(Self {
            app_data_dir,
            playlists_dir,
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Opens the database, but if an existing file is unusable (corrupt, interrupted
    /// migration) moves it aside as `Ciacco.db.corrupt*` and starts fresh instead of
    /// letting setup panic on every launch.
    pub fn open_at_recovering(app_data_dir: PathBuf) -> DbResult<Self> {
        match Self::open_at(app_data_dir.clone()) {
            Ok(db) => Ok(db),
            Err(err) => {
                let db_path = app_data_dir.join(DB_FILE);
                if !db_path.exists() {
                    return Err(err);
                }
                let mut backup = app_data_dir.join(format!("{DB_FILE}.corrupt"));
                let mut n = 1;
                while backup.exists() {
                    backup = app_data_dir.join(format!("{DB_FILE}.corrupt-{n}"));
                    n += 1;
                }
                if let Err(rename_err) = fs::rename(&db_path, &backup) {
                    log::error!("[Database] Failed to move unusable database aside: {rename_err}");
                    return Err(err);
                }
                let backup_name = backup
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("{DB_FILE}.corrupt"));
                for suffix in ["-wal", "-shm", "-journal"] {
                    let sidecar = app_data_dir.join(format!("{DB_FILE}{suffix}"));
                    if sidecar.exists() {
                        let _ = fs::rename(
                            &sidecar,
                            app_data_dir.join(format!("{backup_name}{suffix}")),
                        );
                    }
                }
                log::error!(
                    "[Database] Database unusable ({err}); moved to '{}' and starting fresh",
                    backup.display()
                );
                Self::open_at(app_data_dir)
            }
        }
    }

    /// Opens an in-memory SQLite database initialized with the legacy schema.
    pub fn open_in_memory(app_data_dir: PathBuf, playlists_dir: PathBuf) -> DbResult<Self> {
        let conn = Connection::open_in_memory()?;
        initialize_database(&conn)?;
        Ok(Self {
            app_data_dir,
            playlists_dir,
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn app_data_dir(&self) -> &Path {
        &self.app_data_dir
    }

    pub fn playlists_dir(&self) -> &Path {
        &self.playlists_dir
    }

    pub fn custom_playlists_dir(&self) -> PathBuf {
        playlists::custom_playlists_dir(&self.playlists_dir)
    }

    pub fn cover_art_dir(&self) -> PathBuf {
        self.app_data_dir.join("Cache").join("CoverArt")
    }

    pub fn artist_art_dir(&self) -> PathBuf {
        self.app_data_dir.join("Cache").join("ArtistArt")
    }

    /// Resolves a raw `AlbumArtwork.ArtworkID` into `<appData>/Cache/CoverArt/<ArtworkID>.jpg`.
    pub fn resolve_cover_art_path(&self, raw_id: Option<&str>) -> Option<String> {
        let id = raw_id?.trim();
        if id.is_empty() {
            return None;
        }
        let path = Path::new(id);
        if path.is_absolute() {
            return Some(id.to_string());
        }
        let file_name = cover_art_filename(id);
        Some(
            self.cover_art_dir()
                .join(file_name)
                .to_string_lossy()
                .to_string(),
        )
    }

    /// Resolves a raw `ArtistArtwork.ArtworkID` into `<appData>/Cache/ArtistArt/<ArtworkID>.jpg`.
    pub fn resolve_artist_art_path(&self, raw_id: Option<&str>) -> Option<String> {
        let id = raw_id?.trim();
        if id.is_empty() {
            return None;
        }
        let path = Path::new(id);
        if path.is_absolute() {
            return Some(id.to_string());
        }
        let file_name = cover_art_filename(id);
        Some(
            self.artist_art_dir()
                .join(file_name)
                .to_string_lossy()
                .to_string(),
        )
    }

    fn lock_conn(&self) -> DbResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| DbError::Message("SQLite connection lock poisoned".into()))
    }

    // --- Folders ---

    pub fn get_folders(&self) -> DbResult<Vec<Folder>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT FolderID, COALESCE(Path, ''), COALESCE(ShowInCollection, 1)
             FROM Folder
             ORDER BY Path COLLATE NOCASE ASC",
        )?;
        let folders = stmt
            .query_map([], |row| {
                Ok(Folder {
                    id: col_i64(row, 0)?,
                    path: col_string(row, 1)?,
                    show_in_collection: col_bool(row, 2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(folders)
    }

    pub fn add_folder(&self, path: &str) -> DbResult<Folder> {
        let trimmed = trim_trailing_path_separators(path);
        if trimmed.is_empty() {
            return Err(DbError::Message("Folder path cannot be empty".into()));
        }
        let sp = safe_path(trimmed);
        let conn = self.lock_conn()?;

        // Return existing folder if already present (case-insensitive SafePath match,
        // treating `/` and `\` as the same separator), re-enabling ShowInCollection if hidden.
        if let Some(mut existing) = conn
            .query_row(
                "SELECT FolderID, COALESCE(Path, ''), COALESCE(ShowInCollection, 1)
                 FROM Folder
                 WHERE REPLACE(SafePath, '\\', '/') = REPLACE(?1, '\\', '/')",
                params![sp],
                |row| {
                    Ok(Folder {
                        id: col_i64(row, 0)?,
                        path: col_string(row, 1)?,
                        show_in_collection: col_bool(row, 2)?,
                    })
                },
            )
            .optional()?
        {
            if !existing.show_in_collection {
                conn.execute(
                    "UPDATE Folder SET ShowInCollection = 1 WHERE FolderID = ?1",
                    params![existing.id],
                )?;
                existing.show_in_collection = true;
            }
            return Ok(existing);
        }

        conn.execute(
            "INSERT INTO Folder (Path, SafePath, ShowInCollection) VALUES (?1, ?2, 1)",
            params![trimmed, sp],
        )?;
        let id = conn.last_insert_rowid();
        Ok(Folder {
            id,
            path: trimmed.to_string(),
            show_in_collection: true,
        })
    }

    pub fn remove_folder(&self, folder_id: i64) -> DbResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        // Capture candidate tracks associated with this folder before removing its links.
        let candidate_tracks: Vec<(i64, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT t.TrackID, COALESCE(t.SafePath, ''), COALESCE(t.AlbumKey, '')
                 FROM Track t
                 INNER JOIN FolderTrack ft ON ft.TrackID = t.TrackID
                 WHERE ft.FolderID = ?1",
            )?;
            let rows = stmt
                .query_map(params![folder_id], |row| {
                    Ok((col_i64(row, 0)?, col_string(row, 1)?, col_string(row, 2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        tx.execute(
            "DELETE FROM FolderTrack WHERE FolderID = ?1",
            params![folder_id],
        )?;
        tx.execute("DELETE FROM Folder WHERE FolderID = ?1", params![folder_id])?;

        let remaining_folders: Vec<String> = {
            let mut stmt = tx.prepare("SELECT COALESCE(SafePath, '') FROM Folder")?;
            let rows = stmt
                .query_map([], |row| col_string(row, 0))?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        // Delete ONLY tracks that have no remaining FolderTrack rows AND are not under any remaining Folder.
        let mut removed_art_keys: HashSet<String> = HashSet::new();
        for (track_id, track_safe_path, album_key) in candidate_tracks {
            let has_other_link: bool = tx
                .query_row(
                    "SELECT 1 FROM FolderTrack WHERE TrackID = ?1 LIMIT 1",
                    params![track_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if has_other_link {
                continue;
            }
            let under_remaining_folder = remaining_folders
                .iter()
                .any(|folder_sp| is_path_under_folder(&track_safe_path, folder_sp));
            if !under_remaining_folder {
                tx.execute("DELETE FROM Track WHERE TrackID = ?1", params![track_id])?;
                removed_art_keys.insert(if album_key.is_empty() {
                    format!("{PER_TRACK_ART_PREFIX}{track_safe_path}")
                } else {
                    album_key
                });
            }
        }

        let stale_cover_paths = self.prune_orphan_album_artwork(&tx, &removed_art_keys)?;
        tx.commit()?;
        for cover_path in stale_cover_paths {
            let _ = fs::remove_file(cover_path);
        }
        Ok(())
    }

    // --- Tracks ---

    pub fn get_tracks(&self, search: Option<&str>) -> DbResult<Vec<Track>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "{TRACK_SELECT_SQL}
             WHERE (t.IndexingSuccess IS NULL OR t.IndexingSuccess = 1)
             ORDER BY COALESCE(t.AlbumTitle, '') COLLATE NOCASE ASC,
                      COALESCE(t.DiscNumber, 0) ASC,
                      COALESCE(t.TrackNumber, 0) ASC,
                      COALESCE(t.TrackTitle, '') COLLATE NOCASE ASC"
        );
        let mut stmt = conn.prepare(&sql)?;

        let mut tracks: Vec<Track> = stmt
            .query_map([], |row| self.map_track_row(row))?
            .collect::<Result<Vec<_>, _>>()?;

        if let Some(query) = normalize_search(search) {
            tracks.retain(|t| track_matches_query(t, &query));
        }

        Ok(tracks)
    }

    pub fn count_tracks(&self) -> DbResult<u64> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM Track t
             WHERE (t.IndexingSuccess IS NULL OR t.IndexingSuccess = 1)",
            [],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    pub fn get_track_by_id(&self, track_id: i64) -> DbResult<Option<Track>> {
        let conn = self.lock_conn()?;
        let sql = format!("{TRACK_SELECT_SQL} WHERE t.TrackID = ?1");
        let track = conn
            .query_row(&sql, params![track_id], |row| self.map_track_row(row))
            .optional()?;
        Ok(track)
    }

    pub fn get_track_by_path(&self, path: &str) -> DbResult<Option<Track>> {
        let sp = safe_path(path);
        let conn = self.lock_conn()?;
        let sql = format!("{TRACK_SELECT_SQL} WHERE t.SafePath = ?1");
        let track = conn
            .query_row(&sql, params![sp], |row| self.map_track_row(row))
            .optional()?;
        Ok(track)
    }

    pub fn get_audio_hash(&self, track_id: i64) -> DbResult<Option<String>> {
        let conn = self.lock_conn()?;
        let hash = conn
            .query_row(
                "SELECT AudioHash FROM Track WHERE TrackID = ?1",
                params![track_id],
                |row| col_opt_string(row, 0),
            )
            .optional()?
            .flatten()
            .filter(|hash| !hash.is_empty());
        Ok(hash)
    }

    pub fn set_has_lyrics(&self, track_id: i64, has_lyrics: bool) -> DbResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE Track SET HasLyrics = ?1 WHERE TrackID = ?2",
            params![if has_lyrics { 1 } else { 0 }, track_id],
        )?;
        Ok(())
    }

    pub fn get_app_lyrics(&self, audio_hash: &str) -> DbResult<Option<StoredLyrics>> {
        let conn = self.lock_conn()?;
        Ok(conn
            .query_row(
                "SELECT Lrc, Source FROM Lyrics WHERE AudioHash = ?1",
                params![audio_hash],
                |row| {
                    Ok(StoredLyrics {
                        lrc: col_string(row, 0)?,
                        source: col_string(row, 1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_app_lyrics(
        &self,
        audio_hash: &str,
        track_path: &str,
        lrc: &str,
        source: &str,
    ) -> DbResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO Lyrics (AudioHash, TrackPath, Lrc, Source, UpdatedAt)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(AudioHash) DO UPDATE SET
                 TrackPath = excluded.TrackPath,
                 Lrc = excluded.Lrc,
                 Source = excluded.Source,
                 UpdatedAt = excluded.UpdatedAt",
            params![audio_hash, safe_path(track_path), lrc, source, now_millis()],
        )?;
        Ok(())
    }

    /// Fills `AudioHash` for rows indexed by older builds, one bounded batch at a
    /// time. Hashing happens outside the connection lock so playback stats and the
    /// indexer keep writing. Unreadable files get `''` so they are not retried
    /// until the next scan rewrites the row.
    pub fn backfill_audio_hashes(&self) -> DbResult<usize> {
        const BATCH: i64 = 32;
        let mut filled = 0usize;
        loop {
            let batch: Vec<(i64, String)> = {
                let conn = self.lock_conn()?;
                let mut stmt = conn.prepare(
                    "SELECT TrackID, Path FROM Track
                     WHERE AudioHash IS NULL AND COALESCE(Path, '') <> ''
                     ORDER BY TrackID LIMIT ?1",
                )?;
                let rows = stmt.query_map(params![BATCH], |row| {
                    Ok((col_i64(row, 0)?, col_string(row, 1)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            if batch.is_empty() {
                break;
            }
            for (track_id, path) in batch {
                let hash = audio_hash_for_path(Path::new(&path));
                let conn = self.lock_conn()?;
                match hash {
                    Some(hash) => {
                        filled += conn.execute(
                            "UPDATE Track SET AudioHash = ?1,
                                HasLyrics = CASE
                                    WHEN COALESCE(HasLyrics, 0) = 1
                                      OR EXISTS (SELECT 1 FROM Lyrics WHERE AudioHash = ?1)
                                    THEN 1 ELSE 0 END
                             WHERE TrackID = ?2 AND (AudioHash IS NULL OR AudioHash = '')",
                            params![hash, track_id],
                        )?;
                    }
                    None => {
                        conn.execute(
                            "UPDATE Track SET AudioHash = ''
                             WHERE TrackID = ?1 AND (AudioHash IS NULL OR AudioHash = '')",
                            params![track_id],
                        )?;
                    }
                }
            }
        }
        Ok(filled)
    }

    pub fn set_audio_hash(&self, track_id: i64, audio_hash: &str) -> DbResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE Track SET AudioHash = ?1 WHERE TrackID = ?2",
            params![audio_hash, track_id],
        )?;
        Ok(())
    }

    pub fn save_track_analysis(&self, analysis: &TrackAnalysis) -> DbResult<()> {
        let features = serde_json::to_string(&analysis.features).unwrap_or_else(|_| "{}".into());
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO TrackAnalysis (
                 AudioHash, TrackPath, FileSize, FileMtime, Bpm, KeyRoot, Mode,
                 Energy, Arousal, Valence, MoodLabel, MoodSource, MoodConfidence,
                 FeaturesJson, Sampled, AnalyzerVersion, AnalyzedAt
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(AudioHash) DO UPDATE SET
                 TrackPath = excluded.TrackPath,
                 FileSize = excluded.FileSize,
                 FileMtime = excluded.FileMtime,
                 Bpm = excluded.Bpm,
                 KeyRoot = excluded.KeyRoot,
                 Mode = excluded.Mode,
                 Energy = excluded.Energy,
                 Arousal = excluded.Arousal,
                 Valence = excluded.Valence,
                 MoodLabel = excluded.MoodLabel,
                 MoodSource = excluded.MoodSource,
                 MoodConfidence = excluded.MoodConfidence,
                 FeaturesJson = excluded.FeaturesJson,
                 Sampled = excluded.Sampled,
                 AnalyzerVersion = excluded.AnalyzerVersion,
                 AnalyzedAt = excluded.AnalyzedAt",
            params![
                analysis.audio_hash,
                analysis.track_path,
                analysis.file_size,
                analysis.file_mtime,
                analysis.bpm as f64,
                analysis.key_root as i64,
                analysis.mode,
                analysis.energy as f64,
                analysis.arousal as f64,
                analysis.valence as f64,
                analysis.mood_label,
                analysis.mood_source,
                analysis.mood_confidence as f64,
                features,
                if analysis.sampled { 1 } else { 0 },
                analysis.analyzer_version as i64,
                analysis.analyzed_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_track_analysis(&self, audio_hash: &str) -> DbResult<Option<TrackAnalysis>> {
        let conn = self.lock_conn()?;
        let sql = format!("SELECT {ANALYSIS_COLUMNS} FROM TrackAnalysis a WHERE a.AudioHash = ?1");
        Ok(conn
            .query_row(&sql, params![audio_hash], |row| map_analysis_row(row, 0))
            .optional()?)
    }

    fn analyses_by_track_id(&self) -> DbResult<HashMap<i64, TrackAnalysis>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "SELECT t.TrackID, {ANALYSIS_COLUMNS}
             FROM TrackAnalysis a
             JOIN Track t ON t.AudioHash = a.AudioHash
             WHERE COALESCE(t.IndexingSuccess, 1) = 1"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| Ok((col_i64(row, 0)?, map_analysis_row(row, 1)?)))?;
        let mut analyses = HashMap::new();
        for row in rows {
            let (track_id, analysis) = row?;
            analyses.insert(track_id, analysis);
        }
        Ok(analyses)
    }

    /// Ranks the library against one track: DSP features when both have an
    /// analysis, plus metadata and the user's own usage signals.
    pub fn find_similar_tracks(&self, track_id: i64, limit: usize) -> DbResult<Vec<SimilarTrack>> {
        let Some(target) = self.get_track_by_id(track_id)? else {
            return Ok(Vec::new());
        };
        let tracks = self.get_tracks(None)?;
        let analyses = self.analyses_by_track_id()?;
        let target_analysis = analyses.get(&track_id);
        let mut scored: Vec<SimilarTrack> = tracks
            .into_iter()
            .filter(|track| track.id != track_id)
            .map(|track| {
                let score =
                    similarity_score(&target, target_analysis, &track, analyses.get(&track.id));
                SimilarTrack { track, score }
            })
            .collect();
        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        scored.truncate(limit.clamp(1, 200));
        Ok(scored)
    }

    fn map_track_row(&self, row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
        let raw_artists = col_opt_string(row, 4)?;
        let raw_album_artists = col_opt_string(row, 6)?;
        let raw_genres = col_opt_string(row, 8)?;
        let raw_artwork_id = col_opt_string(row, 26)?;

        Ok(Track {
            id: col_i64(row, 0)?,
            path: col_string(row, 1)?,
            file_name: col_string(row, 2)?,
            title: col_string(row, 3)?,
            artists: parse_delimited(raw_artists.as_deref()),
            album_title: col_string(row, 5)?,
            album_artists: parse_delimited(raw_album_artists.as_deref()),
            album_key: col_string(row, 7)?,
            genres: parse_delimited(raw_genres.as_deref()),
            track_number: col_u32(row, 9)?,
            track_count: col_u32(row, 10)?,
            disc_number: col_u32(row, 11)?,
            disc_count: col_u32(row, 12)?,
            duration_ms: col_u64(row, 13)?,
            year: col_u32(row, 14)?,
            bit_rate: col_u32(row, 15)?,
            sample_rate: col_u32(row, 16)?,
            file_size: col_u64(row, 17)?,
            mime_type: col_string(row, 18)?,
            rating: col_i32(row, 19)?,
            love: col_i32(row, 20)?,
            play_count: col_i32(row, 21)?,
            skip_count: col_i32(row, 22)?,
            date_added: col_i64(row, 23)?,
            date_last_played: col_i64(row, 24)?,
            has_lyrics: col_bool(row, 25)?,
            artwork_id: self.resolve_cover_art_path(raw_artwork_id.as_deref()),
            replay_gain_track_gain: col_opt_f64(row, 27)?,
            replay_gain_track_peak: col_opt_f64(row, 28)?,
            replay_gain_album_gain: col_opt_f64(row, 29)?,
            replay_gain_album_peak: col_opt_f64(row, 30)?,
        })
    }

    pub fn set_track_rating(&self, track_id: i64, rating: i32) -> DbResult<()> {
        // The UI works in half-stars (0..10); the legacy column is whole stars (0..5).
        let new_rating = rating.clamp(0, 10);
        let clamped_legacy = ((new_rating + 1) / 2).min(5);

        // One transaction so a crash cannot leave Track and TrackStatistic out of sync.
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        ensure_track_statistic(&tx, track_id)?;
        tx.execute(
            "UPDATE Track SET Rating = ?1, NewRating = ?2 WHERE TrackID = ?3",
            params![clamped_legacy, new_rating, track_id],
        )?;
        tx.execute(
            "UPDATE TrackStatistic SET Rating = ?1, NewRating = ?2
             WHERE SafePath = (SELECT SafePath FROM Track WHERE TrackID = ?3)",
            params![clamped_legacy, new_rating, track_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_track_love(&self, track_id: i64, love: i32) -> DbResult<()> {
        let clamped = love.clamp(-1, 1);
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        ensure_track_statistic(&tx, track_id)?;
        tx.execute(
            "UPDATE Track SET Love = ?1 WHERE TrackID = ?2",
            params![clamped, track_id],
        )?;
        tx.execute(
            "UPDATE TrackStatistic SET Love = ?1
             WHERE SafePath = (SELECT SafePath FROM Track WHERE TrackID = ?2)",
            params![clamped, track_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_track_play(&self, track_id: i64) -> DbResult<()> {
        let now = now_millis();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        ensure_track_statistic(&tx, track_id)?;
        tx.execute(
            "UPDATE Track
             SET PlayCount = COALESCE(PlayCount, 0) + 1, DateLastPlayed = ?1
             WHERE TrackID = ?2",
            params![now, track_id],
        )?;
        tx.execute(
            "UPDATE TrackStatistic
             SET PlayCount = COALESCE(PlayCount, 0) + 1, DateLastPlayed = ?1
             WHERE SafePath = (SELECT SafePath FROM Track WHERE TrackID = ?2)",
            params![now, track_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_track_skip(&self, track_id: i64) -> DbResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        ensure_track_statistic(&tx, track_id)?;
        tx.execute(
            "UPDATE Track SET SkipCount = COALESCE(SkipCount, 0) + 1 WHERE TrackID = ?1",
            params![track_id],
        )?;
        tx.execute(
            "UPDATE TrackStatistic
             SET SkipCount = COALESCE(SkipCount, 0) + 1
             WHERE SafePath = (SELECT SafePath FROM Track WHERE TrackID = ?1)",
            params![track_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Snapshots non-default track stats keyed by `SafePath` for LAN sync manifests.
    pub fn get_sync_track_stats(&self) -> DbResult<HashMap<String, SyncTrackStats>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT COALESCE(SafePath, ''),
                    COALESCE(NewRating, COALESCE(Rating, 0) * 2),
                    COALESCE(Love, 0),
                    COALESCE(PlayCount, 0),
                    COALESCE(SkipCount, 0),
                    COALESCE(DateLastPlayed, 0)
             FROM Track
             WHERE COALESCE(NewRating, COALESCE(Rating, 0) * 2) != 0
                OR COALESCE(Love, 0) != 0
                OR COALESCE(PlayCount, 0) != 0
                OR COALESCE(SkipCount, 0) != 0
                OR COALESCE(DateLastPlayed, 0) != 0",
        )?;
        let mut map = HashMap::new();
        let rows = stmt.query_map([], |row| {
            Ok((
                col_string(row, 0)?,
                SyncTrackStats {
                    rating: col_i32(row, 1)?,
                    love: col_i32(row, 2)?,
                    play_count: col_i32(row, 3)?,
                    skip_count: col_i32(row, 4)?,
                    date_last_played: col_i64(row, 5)?,
                },
            ))
        })?;
        for row in rows.flatten() {
            if !row.0.is_empty() {
                map.insert(row.0, row.1);
            }
        }
        Ok(map)
    }

    /// Applies synced track stats (`(local_abs_path, stats)`) inside a single SQLite transaction.
    pub fn apply_sync_stats_snapshot(
        &self,
        entries: &[(String, SyncTrackStats)],
    ) -> DbResult<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        let mut applied = 0usize;
        {
            let mut find_track = tx.prepare(
                "SELECT TrackID, COALESCE(Path, ''), COALESCE(SafePath, '') FROM Track WHERE SafePath = ?1 LIMIT 1",
            )?;
            // Merge, never overwrite: plays, skips and ratings earned on the phone
            // must survive a sync from the PC (and vice versa).
            let mut update_track = tx.prepare(
                "UPDATE Track
                 SET Rating = MAX(Rating, ?1), NewRating = MAX(NewRating, ?2), Love = MAX(Love, ?3),
                     PlayCount = MAX(PlayCount, ?4), SkipCount = MAX(SkipCount, ?5),
                     DateLastPlayed = MAX(DateLastPlayed, ?6)
                 WHERE TrackID = ?7",
            )?;
            let mut find_stat = tx.prepare(
                "SELECT TrackStatisticID FROM TrackStatistic WHERE SafePath = ?1 LIMIT 1",
            )?;
            let mut update_stat = tx.prepare(
                "UPDATE TrackStatistic
                 SET Rating = MAX(Rating, ?1), NewRating = MAX(NewRating, ?2), Love = MAX(Love, ?3),
                     PlayCount = MAX(PlayCount, ?4), SkipCount = MAX(SkipCount, ?5),
                     DateLastPlayed = MAX(DateLastPlayed, ?6)
                 WHERE TrackStatisticID = ?7",
            )?;
            let mut insert_stat = tx.prepare(
                "INSERT INTO TrackStatistic (Path, SafePath, Rating, NewRating, Love, PlayCount, SkipCount, DateLastPlayed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut canon_track_map: Option<HashMap<String, (i64, String, String)>> = None;

            for (abs_path, stat) in entries {
                let sp = safe_path(abs_path);
                if sp.is_empty() {
                    continue;
                }
                let direct_match = find_track
                    .query_row(params![sp], |row| {
                        Ok((col_i64(row, 0)?, col_string(row, 1)?, col_string(row, 2)?))
                    })
                    .optional()?;

                let matched = match direct_match {
                    Some(hit) => Some(hit),
                    None => {
                        let map = match canon_track_map.as_ref() {
                            Some(m) => m,
                            None => {
                                let mut built = HashMap::new();
                                let mut all_stmt = tx.prepare(
                                    "SELECT TrackID, COALESCE(Path, ''), COALESCE(SafePath, '') FROM Track",
                                )?;
                                let rows = all_stmt.query_map([], |row| {
                                    Ok((col_i64(row, 0)?, col_string(row, 1)?, col_string(row, 2)?))
                                })?;
                                for row in rows {
                                    let (tid, tpath, tsp) = row?;
                                    if let Ok(canon) = canonicalize_clean(Path::new(&tpath)) {
                                        let csp = safe_path(&canon.to_string_lossy());
                                        if !csp.is_empty() {
                                            built.entry(csp).or_insert((tid, tpath, tsp));
                                        }
                                    }
                                }
                                canon_track_map.insert(built)
                            }
                        };
                        canonicalize_clean(Path::new(abs_path))
                            .ok()
                            .and_then(|canon| {
                                let csp = safe_path(&canon.to_string_lossy());
                                map.get(&csp).cloned()
                            })
                    }
                };

                let Some((track_id, db_path, db_sp)) = matched else {
                    continue;
                };

                let new_rating = stat.rating.clamp(0, 10);
                let legacy_rating = ((new_rating + 1) / 2).min(5);
                let love = stat.love.clamp(-1, 1);
                let play_count = stat.play_count.max(0);
                let skip_count = stat.skip_count.max(0);
                let date_last_played = stat.date_last_played.max(0);

                update_track.execute(params![
                    legacy_rating,
                    new_rating,
                    love,
                    play_count,
                    skip_count,
                    date_last_played,
                    track_id,
                ])?;

                let stat_id: Option<i64> = find_stat
                    .query_row(params![db_sp], |row| col_i64(row, 0))
                    .optional()?;
                if let Some(id) = stat_id {
                    update_stat.execute(params![
                        legacy_rating,
                        new_rating,
                        love,
                        play_count,
                        skip_count,
                        date_last_played,
                        id,
                    ])?;
                } else {
                    insert_stat.execute(params![
                        db_path,
                        db_sp,
                        legacy_rating,
                        new_rating,
                        love,
                        play_count,
                        skip_count,
                        date_last_played,
                    ])?;
                }
                applied += 1;
            }
        }
        tx.commit()?;
        Ok(applied)
    }

    pub fn get_recently_played(&self, limit: usize) -> DbResult<Vec<Track>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let sql = format!(
            "{TRACK_SELECT_SQL}
             WHERE (t.IndexingSuccess IS NULL OR t.IndexingSuccess = 1)
               AND COALESCE(t.DateLastPlayed, 0) > 0
             ORDER BY COALESCE(t.DateLastPlayed, 0) DESC
             LIMIT ?1"
        );
        let mut stmt = conn.prepare(&sql)?;

        let tracks = stmt
            .query_map(params![limit as i64], |row| self.map_track_row(row))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(tracks)
    }

    pub fn get_most_played(&self, limit: usize) -> DbResult<Vec<Track>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let sql = format!(
            "{TRACK_SELECT_SQL}
             WHERE (t.IndexingSuccess IS NULL OR t.IndexingSuccess = 1)
               AND COALESCE(t.PlayCount, 0) > 0
             ORDER BY COALESCE(t.PlayCount, 0) DESC, COALESCE(t.DateLastPlayed, 0) DESC
             LIMIT ?1"
        );
        let mut stmt = conn.prepare(&sql)?;

        let tracks = stmt
            .query_map(params![limit as i64], |row| self.map_track_row(row))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(tracks)
    }

    pub fn get_loved_tracks(&self) -> DbResult<Vec<Track>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "{TRACK_SELECT_SQL}
             WHERE (t.IndexingSuccess IS NULL OR t.IndexingSuccess = 1)
               AND COALESCE(t.Love, 0) = 1
             ORDER BY COALESCE(t.TrackTitle, '') COLLATE NOCASE ASC"
        );
        let mut stmt = conn.prepare(&sql)?;

        let tracks = stmt
            .query_map([], |row| self.map_track_row(row))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(tracks)
    }

    /// One Track read feeds every collection view, so a library refresh is a single scan.
    pub fn get_library_snapshot(&self) -> DbResult<LibrarySnapshot> {
        let tracks = self.get_tracks(None)?;
        let albums = Self::albums_from_tracks(&tracks);
        let artist_artwork_map = self.load_artist_artwork_map()?;
        let artists = Self::artists_from_tracks(&tracks, &artist_artwork_map);
        let genres = Self::genres_from_tracks(&tracks);
        let folders = self.get_folders()?;
        let playlists = self.get_playlists()?;
        let custom_playlists = self.get_custom_playlists()?;
        Ok(LibrarySnapshot {
            folders,
            tracks,
            albums,
            artists,
            genres,
            playlists,
            custom_playlists,
        })
    }

    // --- Albums ---

    #[cfg(test)]
    pub fn get_albums(&self, search: Option<&str>) -> DbResult<Vec<Album>> {
        let mut albums = Self::albums_from_tracks(&self.get_tracks(None)?);

        if let Some(query) = normalize_search(search) {
            albums.retain(|album| {
                album.title.to_lowercase().contains(&query)
                    || album
                        .album_artists
                        .iter()
                        .any(|a| a.to_lowercase().contains(&query))
                    || album
                        .artists
                        .iter()
                        .any(|a| a.to_lowercase().contains(&query))
                    || album
                        .genres
                        .iter()
                        .any(|g| g.to_lowercase().contains(&query))
            });
        }

        Ok(albums)
    }

    fn albums_from_tracks(tracks: &[Track]) -> Vec<Album> {
        let mut grouped: BTreeMap<String, AlbumAccumulator> = BTreeMap::new();

        for track in tracks {
            let key = if track.album_key.is_empty() {
                if track.album_title.is_empty() {
                    continue;
                }
                track.album_title.to_lowercase()
            } else {
                track.album_key.clone()
            };

            let acc = grouped
                .entry(key.clone())
                .or_insert_with(|| AlbumAccumulator {
                    album_key: key,
                    title: track.album_title.clone(),
                    album_artists: Vec::new(),
                    album_artists_seen: HashSet::new(),
                    artists: Vec::new(),
                    artists_seen: HashSet::new(),
                    genres: Vec::new(),
                    genres_seen: HashSet::new(),
                    year: track.year,
                    track_count: 0,
                    duration_ms: 0,
                    date_added: track.date_added,
                    artwork_id: track.artwork_id.clone(),
                });

            if acc.title.is_empty() && !track.album_title.is_empty() {
                acc.title = track.album_title.clone();
            }
            if acc.year == 0 && track.year > 0 {
                acc.year = track.year;
            }
            if track.date_added > acc.date_added {
                acc.date_added = track.date_added;
            }
            if acc.artwork_id.is_none() && track.artwork_id.is_some() {
                acc.artwork_id = track.artwork_id.clone();
            }

            for aa in &track.album_artists {
                if acc.album_artists_seen.insert(aa.to_lowercase()) {
                    acc.album_artists.push(aa.clone());
                }
            }
            for a in &track.artists {
                if acc.artists_seen.insert(a.to_lowercase()) {
                    acc.artists.push(a.clone());
                }
            }
            for g in &track.genres {
                if acc.genres_seen.insert(g.to_lowercase()) {
                    acc.genres.push(g.clone());
                }
            }

            acc.track_count += 1;
            acc.duration_ms += track.duration_ms;
        }

        let mut albums: Vec<Album> = grouped
            .into_values()
            .map(AlbumAccumulator::into_album)
            .collect();
        albums.sort_by_cached_key(|a| a.title.to_lowercase());
        albums
    }

    // --- Artists ---

    #[cfg(test)]
    pub fn get_artists(&self, search: Option<&str>) -> DbResult<Vec<Artist>> {
        let artist_artwork_map = self.load_artist_artwork_map()?;
        let mut artists = Self::artists_from_tracks(&self.get_tracks(None)?, &artist_artwork_map);

        if let Some(query) = normalize_search(search) {
            artists.retain(|a| a.name.to_lowercase().contains(&query));
        }

        Ok(artists)
    }

    fn artists_from_tracks(
        tracks: &[Track],
        artist_artwork_map: &HashMap<String, String>,
    ) -> Vec<Artist> {
        let mut acc_map: HashMap<String, ArtistAccumulator> = HashMap::new();

        for track in tracks {
            let mut track_artist_keys: HashSet<String> = HashSet::new();
            let combined = track.artists.iter().chain(track.album_artists.iter());

            for name in combined {
                let lower = name.to_lowercase();
                if !track_artist_keys.insert(lower.clone()) {
                    continue;
                }
                let entry = acc_map
                    .entry(lower.clone())
                    .or_insert_with(|| ArtistAccumulator {
                        name: name.clone(),
                        albums: HashSet::new(),
                        track_count: 0,
                        artwork_id: artist_artwork_map.get(&lower).cloned(),
                        fallback_artwork: None,
                    });
                entry.track_count += 1;
                if entry.fallback_artwork.is_none() {
                    entry.fallback_artwork = track.artwork_id.clone();
                }
                if !track.album_key.is_empty() {
                    entry.albums.insert(track.album_key.clone());
                } else if !track.album_title.is_empty() {
                    entry.albums.insert(track.album_title.to_lowercase());
                }
            }
        }

        let mut artists: Vec<Artist> = acc_map
            .into_values()
            .map(|acc| Artist {
                name: acc.name,
                album_count: acc.albums.len() as u32,
                track_count: acc.track_count,
                // ArtistArtwork is never populated; fall back to a cover so the row isn't a bare initial.
                artwork_id: acc.artwork_id.or(acc.fallback_artwork),
            })
            .collect();

        artists.sort_by_cached_key(|a| a.name.to_lowercase());
        artists
    }

    fn load_artist_artwork_map(&self) -> DbResult<HashMap<String, String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT COALESCE(Artist, ''), COALESCE(ArtworkID, '') FROM ArtistArtwork")?;
        let mut map = HashMap::new();
        let rows = stmt.query_map([], |row| Ok((col_string(row, 0)?, col_string(row, 1)?)))?;
        for row in rows.flatten() {
            let artist = row.0.trim();
            if artist.is_empty() {
                continue;
            }
            if let Some(resolved) = self.resolve_artist_art_path(Some(&row.1)) {
                map.insert(artist.to_lowercase(), resolved);
            }
        }
        Ok(map)
    }

    // --- Genres ---

    #[cfg(test)]
    pub fn get_genres(&self) -> DbResult<Vec<Genre>> {
        Ok(Self::genres_from_tracks(&self.get_tracks(None)?))
    }

    fn genres_from_tracks(tracks: &[Track]) -> Vec<Genre> {
        let mut acc_map: HashMap<String, GenreAccumulator> = HashMap::new();

        for track in tracks {
            let mut seen_in_track = HashSet::new();
            for genre in &track.genres {
                let lower = genre.to_lowercase();
                if !seen_in_track.insert(lower.clone()) {
                    continue;
                }
                let entry = acc_map.entry(lower).or_insert_with(|| GenreAccumulator {
                    name: genre.clone(),
                    albums: HashSet::new(),
                    track_count: 0,
                });
                entry.track_count += 1;
                if !track.album_key.is_empty() {
                    entry.albums.insert(track.album_key.clone());
                } else if !track.album_title.is_empty() {
                    entry.albums.insert(track.album_title.to_lowercase());
                }
            }
        }

        let mut genres: Vec<Genre> = acc_map
            .into_values()
            .map(|acc| Genre {
                name: acc.name,
                album_count: acc.albums.len() as u32,
                track_count: acc.track_count,
            })
            .collect();

        genres.sort_by_cached_key(|g| g.name.to_lowercase());
        genres
    }

    // --- Playlists ---

    pub fn get_playlists(&self) -> DbResult<Vec<Playlist>> {
        playlists::list_playlists(&self.playlists_dir)
    }

    pub fn get_custom_playlists(&self) -> DbResult<Vec<CustomPlaylist>> {
        playlists::list_custom_playlists(&self.playlists_dir)
    }

    pub fn create_custom_playlist(
        &self,
        name: &str,
        track_paths: &[String],
        created_at: Option<i64>,
    ) -> DbResult<CustomPlaylist> {
        playlists::create_custom_playlist(&self.playlists_dir, name, track_paths, created_at)
    }

    pub fn set_custom_playlist_tracks(&self, path: &str, track_paths: &[String]) -> DbResult<()> {
        playlists::set_custom_playlist_tracks(&self.playlists_dir, path, track_paths)
    }

    pub fn rename_custom_playlist(&self, path: &str, name: &str) -> DbResult<CustomPlaylist> {
        playlists::rename_custom_playlist(&self.playlists_dir, path, name)
    }

    pub fn delete_custom_playlist(&self, path: &str) -> DbResult<()> {
        playlists::delete_custom_playlist(&self.playlists_dir, path)
    }

    /// Reads the track entries of one playlist. Restricted to playlist files inside the
    /// managed playlists folder so the renderer cannot read arbitrary files.
    pub fn get_playlist_entries(&self, path: &str) -> DbResult<Vec<String>> {
        let playlist_path = Path::new(path);
        if !is_path_under_folder(path, &self.playlists_dir.to_string_lossy())
            || !playlists::is_playlist_file(playlist_path)
        {
            return Err(DbError::Message(format!(
                "Not a playlist in the playlists folder: {path}"
            )));
        }
        playlists::read_playlist_entries(playlist_path)
    }

    // --- Settings Persistence (`v2-settings.json`) ---

    pub fn load_settings(&self) -> DbResult<AppSettings> {
        settings::load_settings(&self.app_data_dir)
    }

    pub fn save_settings(&self, app_settings: &AppSettings) -> DbResult<()> {
        settings::save_settings(&self.app_data_dir, app_settings)
    }

    // --- Internal Indexer Helpers ---

    pub(crate) fn load_existing_track_index(
        &self,
    ) -> DbResult<HashMap<String, ExistingTrackIndex>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT TrackID, COALESCE(Path, ''), COALESCE(SafePath, ''),
                    COALESCE(DateFileModified, 0), COALESCE(FileSize, 0),
                    COALESCE(AlbumKey, '')
             FROM Track",
        )?;
        let mut map = HashMap::new();
        let rows = stmt.query_map([], |row| {
            Ok((
                col_string(row, 2)?,
                ExistingTrackIndex {
                    track_id: col_i64(row, 0)?,
                    path: col_string(row, 1)?,
                    date_file_modified: col_i64(row, 3)?,
                    file_size: col_i64(row, 4)?,
                    album_key: col_string(row, 5)?,
                },
            ))
        })?;
        for row in rows.flatten() {
            if !row.0.is_empty() {
                map.insert(row.0, row.1);
            }
        }
        Ok(map)
    }

    pub(crate) fn load_existing_album_artwork_keys(&self) -> DbResult<HashSet<String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT COALESCE(AlbumKey, ''), COALESCE(ArtworkID, '') FROM AlbumArtwork WHERE ArtworkID IS NOT NULL AND ArtworkID != ''",
        )?;
        let cover_dir = self.cover_art_dir();
        let keys = stmt
            .query_map([], |row| Ok((col_string(row, 0)?, col_string(row, 1)?)))?
            .filter_map(Result::ok)
            .filter(|(key, artwork_id)| {
                // A row whose cached JPEG vanished or was truncated by a crash is not
                // "existing": re-extract it on the next scan so covers self-heal.
                !key.is_empty()
                    && cover_dir
                        .join(cover_art_filename(artwork_id))
                        .metadata()
                        .map(|m| m.len() > 0)
                        .unwrap_or(false)
            })
            .map(|(key, _)| key)
            .collect();
        Ok(keys)
    }

    /// Commits all newly scanned/updated tracks, unchanged `FolderTrack` links, and
    /// newly extracted `AlbumArtwork` rows inside a single SQLite transaction.
    pub(crate) fn commit_indexed_batch(
        &self,
        tracks: &[IndexedTrackData],
        unchanged_links: &[(i64, i64)],
        new_artworks: &[(String, String)],
    ) -> DbResult<usize> {
        if tracks.is_empty() && unchanged_links.is_empty() && new_artworks.is_empty() {
            return Ok(0);
        }

        let now = now_millis();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        {
            let mut find_track_stmt =
                tx.prepare("SELECT TrackID FROM Track WHERE SafePath = ?1")?;
            let mut update_track_stmt = tx.prepare(
                "UPDATE Track SET
                    Artists = ?1,
                    Genres = ?2,
                    AlbumTitle = ?3,
                    AlbumArtists = ?4,
                    AlbumKey = ?5,
                    Path = ?6,
                    FileName = ?7,
                    MimeType = ?8,
                    FileSize = ?9,
                    BitRate = ?10,
                    SampleRate = ?11,
                    TrackTitle = ?12,
                    TrackNumber = ?13,
                    TrackCount = ?14,
                    DiscNumber = ?15,
                    DiscCount = ?16,
                    Duration = ?17,
                    Year = ?18,
                    HasLyrics = CASE
                        WHEN ?19 = 1 OR EXISTS (SELECT 1 FROM Lyrics WHERE AudioHash = ?27)
                        THEN 1 ELSE 0 END,
                    DateFileCreated = ?20,
                    DateLastSynced = ?21,
                    DateFileModified = ?22,
                    NeedsIndexing = 0,
                    NeedsAlbumArtworkIndexing = 0,
                    IndexingSuccess = 1,
                    IndexingFailureReason = NULL,
                    ReplayGainTrackGain = ?23,
                    ReplayGainTrackPeak = ?24,
                    ReplayGainAlbumGain = ?25,
                    ReplayGainAlbumPeak = ?26,
                    AudioHash = COALESCE(?27, AudioHash),
                    ArtistsKey = ?28
                 WHERE TrackID = ?29",
            )?;
            let mut insert_track_stmt = tx.prepare(
                "INSERT INTO Track (
                    Artists, Genres, AlbumTitle, AlbumArtists, AlbumKey,
                    Path, SafePath, FileName, MimeType, FileSize,
                    BitRate, SampleRate, TrackTitle, TrackNumber, TrackCount,
                    DiscNumber, DiscCount, Duration, Year, HasLyrics,
                    DateAdded, DateFileCreated, DateLastSynced, DateFileModified,
                    NeedsIndexing, NeedsAlbumArtworkIndexing, IndexingSuccess, IndexingFailureReason,
                    Rating, Love, PlayCount, SkipCount, DateLastPlayed,
                    NewRating, ReplayGainTrackGain, ReplayGainTrackPeak,
                    ReplayGainAlbumGain, ReplayGainAlbumPeak, ArtistsKey, AudioHash
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, ?9, ?10,
                    ?11, ?12, ?13, ?14, ?15,
                    ?16, ?17, ?18, ?19,
                    CASE WHEN ?20 = 1 OR EXISTS (SELECT 1 FROM Lyrics WHERE AudioHash = ?30)
                         THEN 1 ELSE 0 END,
                    ?21, ?22, ?23, ?24,
                    0, 0, 1, NULL,
                    COALESCE((SELECT Rating FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0),
                    COALESCE((SELECT Love FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0),
                    COALESCE((SELECT PlayCount FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0),
                    COALESCE((SELECT SkipCount FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0),
                    COALESCE((SELECT DateLastPlayed FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0),
                    COALESCE((SELECT NewRating FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1),
                             (SELECT Rating * 2 FROM TrackStatistic WHERE SafePath = ?7 LIMIT 1), 0), ?25, ?26,
                    ?27, ?28, ?29, ?30
                )",
            )?;
            let mut check_link_stmt = tx.prepare(
                "SELECT 1 FROM FolderTrack WHERE FolderID = ?1 AND TrackID = ?2 LIMIT 1",
            )?;
            let mut insert_link_stmt =
                tx.prepare("INSERT INTO FolderTrack (FolderID, TrackID) VALUES (?1, ?2)")?;
            let mut find_art_stmt = tx.prepare(
                "SELECT AlbumArtworkID, COALESCE(IsManuallySet, 0)
                 FROM AlbumArtwork WHERE AlbumKey = ?1 LIMIT 1",
            )?;
            let mut update_art_stmt =
                tx.prepare("UPDATE AlbumArtwork SET ArtworkID = ?1 WHERE AlbumArtworkID = ?2")?;
            let mut insert_art_stmt = tx.prepare(
                "INSERT INTO AlbumArtwork (AlbumKey, ArtworkID, IsManuallySet)
                 VALUES (?1, ?2, 0)",
            )?;

            for data in tracks {
                let existing_id: Option<i64> = find_track_stmt
                    .query_row(params![data.safe_path], |row| col_i64(row, 0))
                    .optional()?;

                let track_id = if let Some(id) = existing_id {
                    update_track_stmt.execute(params![
                        data.artists_delimited,
                        data.genres_delimited,
                        data.album_title,
                        data.album_artists_delimited,
                        data.album_key,
                        data.path,
                        data.file_name,
                        data.mime_type,
                        data.file_size,
                        data.bit_rate,
                        data.sample_rate,
                        data.track_title,
                        data.track_number,
                        data.track_count,
                        data.disc_number,
                        data.disc_count,
                        data.duration_ms,
                        data.year,
                        if data.has_lyrics { 1 } else { 0 },
                        data.date_file_created,
                        now,
                        data.date_file_modified,
                        data.replay_gain_track_gain,
                        data.replay_gain_track_peak,
                        data.replay_gain_album_gain,
                        data.replay_gain_album_peak,
                        data.audio_hash,
                        data.artists_key,
                        id,
                    ])?;
                    id
                } else {
                    insert_track_stmt.execute(params![
                        data.artists_delimited,
                        data.genres_delimited,
                        data.album_title,
                        data.album_artists_delimited,
                        data.album_key,
                        data.path,
                        data.safe_path,
                        data.file_name,
                        data.mime_type,
                        data.file_size,
                        data.bit_rate,
                        data.sample_rate,
                        data.track_title,
                        data.track_number,
                        data.track_count,
                        data.disc_number,
                        data.disc_count,
                        data.duration_ms,
                        data.year,
                        if data.has_lyrics { 1 } else { 0 },
                        now,
                        data.date_file_created,
                        now,
                        data.date_file_modified,
                        data.replay_gain_track_gain,
                        data.replay_gain_track_peak,
                        data.replay_gain_album_gain,
                        data.replay_gain_album_peak,
                        data.artists_key,
                        data.audio_hash,
                    ])?;
                    tx.last_insert_rowid()
                };

                let link_exists: bool = check_link_stmt
                    .query_row(params![data.folder_id, track_id], |_| Ok(true))
                    .optional()?
                    .unwrap_or(false);
                if !link_exists {
                    insert_link_stmt.execute(params![data.folder_id, track_id])?;
                }
            }

            for &(folder_id, track_id) in unchanged_links {
                let link_exists: bool = check_link_stmt
                    .query_row(params![folder_id, track_id], |_| Ok(true))
                    .optional()?
                    .unwrap_or(false);
                if !link_exists {
                    insert_link_stmt.execute(params![folder_id, track_id])?;
                }
            }

            for (album_key, artwork_id) in new_artworks {
                let existing: Option<(i64, i64)> = find_art_stmt
                    .query_row(params![album_key], |row| {
                        Ok((col_i64(row, 0)?, col_i64(row, 1)?))
                    })
                    .optional()?;
                match existing {
                    Some((id, 0)) => {
                        update_art_stmt.execute(params![artwork_id, id])?;
                    }
                    Some(_) => {}
                    None => {
                        insert_art_stmt.execute(params![album_key, artwork_id])?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok(tracks.len())
    }

    /// Deletes non-manual `AlbumArtwork` rows whose album key no longer has any track and
    /// returns the cached JPEG paths to remove after the transaction commits.
    fn prune_orphan_album_artwork(
        &self,
        conn: &Connection,
        album_keys: &HashSet<String>,
    ) -> DbResult<Vec<PathBuf>> {
        let mut stale_cover_paths = Vec::new();
        for album_key in album_keys {
            let still_used: bool = conn
                .query_row(
                    "SELECT 1 FROM Track t
                     WHERE CASE WHEN COALESCE(t.AlbumKey, '') = '' THEN ?1 || COALESCE(t.SafePath, '')
                                ELSE t.AlbumKey END = ?2
                     LIMIT 1",
                    params![PER_TRACK_ART_PREFIX, album_key],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if still_used {
                continue;
            }
            let artwork_ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT COALESCE(ArtworkID, '') FROM AlbumArtwork
                     WHERE AlbumKey = ?1 AND COALESCE(IsManuallySet, 0) = 0",
                )?;
                let rows = stmt
                    .query_map(params![album_key], |row| col_string(row, 0))?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            };
            if artwork_ids.is_empty() {
                continue;
            }
            conn.execute(
                "DELETE FROM AlbumArtwork WHERE AlbumKey = ?1 AND COALESCE(IsManuallySet, 0) = 0",
                params![album_key],
            )?;
            for artwork_id in artwork_ids {
                // Legacy rows can hold absolute paths; never delete files outside CoverArt.
                if !artwork_id.is_empty() && !Path::new(&artwork_id).is_absolute() {
                    stale_cover_paths
                        .push(self.cover_art_dir().join(cover_art_filename(&artwork_id)));
                }
            }
        }
        Ok(stale_cover_paths)
    }

    pub(crate) fn remove_missing_tracks(&self, tracks: &[(i64, String, String)]) -> DbResult<()> {
        let now = now_millis();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let mut removed_art_keys: HashSet<String> = HashSet::new();
        for (track_id, path, sp) in tracks {
            if let Some(art_key) = tx
                .query_row(
                    "SELECT CASE WHEN COALESCE(AlbumKey, '') = '' THEN ?1 || COALESCE(SafePath, '')
                                 ELSE AlbumKey END
                     FROM Track WHERE TrackID = ?2",
                    params![PER_TRACK_ART_PREFIX, track_id],
                    |row| col_string(row, 0),
                )
                .optional()?
            {
                removed_art_keys.insert(art_key);
            }
            tx.execute(
                "DELETE FROM FolderTrack WHERE TrackID = ?1",
                params![track_id],
            )?;
            tx.execute("DELETE FROM Track WHERE TrackID = ?1", params![track_id])?;
            tx.execute(
                "INSERT OR REPLACE INTO RemovedTrack (TrackID, Path, SafePath, DateRemoved)
                 VALUES (?1, ?2, ?3, ?4)",
                params![track_id, path, sp, now],
            )?;
        }

        // Prune artwork (and its cached JPEG) for albums that lost their last track,
        // leaving manually chosen artwork alone.
        let stale_cover_paths = self.prune_orphan_album_artwork(&tx, &removed_art_keys)?;

        tx.commit()?;
        for cover_path in stale_cover_paths {
            let _ = fs::remove_file(cover_path);
        }
        Ok(())
    }
}

struct AlbumAccumulator {
    album_key: String,
    title: String,
    album_artists: Vec<String>,
    album_artists_seen: HashSet<String>,
    artists: Vec<String>,
    artists_seen: HashSet<String>,
    genres: Vec<String>,
    genres_seen: HashSet<String>,
    year: u32,
    track_count: u32,
    duration_ms: u64,
    date_added: i64,
    artwork_id: Option<String>,
}

impl AlbumAccumulator {
    fn into_album(self) -> Album {
        Album {
            album_key: self.album_key,
            title: self.title,
            album_artists: self.album_artists,
            artists: self.artists,
            year: self.year,
            genres: self.genres,
            track_count: self.track_count,
            duration_ms: self.duration_ms,
            date_added: self.date_added,
            artwork_id: self.artwork_id,
        }
    }
}

struct ArtistAccumulator {
    name: String,
    albums: HashSet<String>,
    track_count: u32,
    artwork_id: Option<String>,
    fallback_artwork: Option<String>,
}

struct GenreAccumulator {
    name: String,
    albums: HashSet<String>,
    track_count: u32,
}

/// Creates the track's TrackStatistic row (copied from Track) if missing, so stats survive
/// the track getting a new row. Call before updating Track so the copy holds the old values.
fn ensure_track_statistic(conn: &Connection, track_id: i64) -> DbResult<()> {
    conn.execute(
        "INSERT INTO TrackStatistic (Path, SafePath, Rating, NewRating, Love, PlayCount, SkipCount, DateLastPlayed)
         SELECT Path, SafePath, Rating, COALESCE(NewRating, COALESCE(Rating, 0) * 2), Love, PlayCount, SkipCount, DateLastPlayed
         FROM Track
         WHERE TrackID = ?1
           AND NOT EXISTS (SELECT 1 FROM TrackStatistic s WHERE s.SafePath = Track.SafePath)",
        params![track_id],
    )?;
    Ok(())
}

fn normalize_search(search: Option<&str>) -> Option<String> {
    let q = search?.trim().to_lowercase();
    if q.is_empty() {
        None
    } else {
        Some(q)
    }
}

fn track_matches_query(track: &Track, query: &str) -> bool {
    track.title.to_lowercase().contains(query)
        || track.album_title.to_lowercase().contains(query)
        || track.file_name.to_lowercase().contains(query)
        || track
            .artists
            .iter()
            .any(|a| a.to_lowercase().contains(query))
        || track
            .album_artists
            .iter()
            .any(|a| a.to_lowercase().contains(query))
        || track
            .genres
            .iter()
            .any(|g| g.to_lowercase().contains(query))
}

fn map_analysis_row(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<TrackAnalysis> {
    let key_root = col_i64(row, offset + 5)?.clamp(0, 11) as u8;
    let mode = col_string(row, offset + 6)?;
    let features_json = col_string(row, offset + 13)?;
    Ok(TrackAnalysis {
        audio_hash: col_string(row, offset)?,
        track_path: col_string(row, offset + 1)?,
        file_size: col_i64(row, offset + 2)?,
        file_mtime: col_i64(row, offset + 3)?,
        bpm: row.get::<_, f64>(offset + 4)? as f32,
        key_root,
        key: crate::models::key_label(key_root, &mode),
        mode,
        energy: row.get::<_, f64>(offset + 7)? as f32,
        arousal: row.get::<_, f64>(offset + 8)? as f32,
        valence: row.get::<_, f64>(offset + 9)? as f32,
        mood_label: col_string(row, offset + 10)?,
        mood_source: col_string(row, offset + 11)?,
        mood_confidence: row.get::<_, f64>(offset + 12)? as f32,
        features: serde_json::from_str(&features_json).unwrap_or_default(),
        sampled: col_bool(row, offset + 14)?,
        analyzer_version: col_u32(row, offset + 15)?,
        analyzed_at: col_i64(row, offset + 16)?,
    })
}

fn analysis_vector(analysis: &TrackAnalysis) -> [f32; 6] {
    [
        (analysis.bpm / 200.0).clamp(0.0, 1.0),
        analysis.energy,
        analysis.valence,
        analysis.arousal,
        (analysis.features.spectral_centroid.max(1.0).log2() / 12.0).clamp(0.0, 1.0),
        (analysis.features.spectral_flux * 8.0).clamp(0.0, 1.0),
    ]
}

fn feature_similarity(a: &TrackAnalysis, b: &TrackAnalysis) -> f32 {
    let a = analysis_vector(a);
    let b = analysis_vector(b);
    let distance = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f32>()
        .sqrt()
        / (a.len() as f32).sqrt();
    (1.0 - distance).clamp(0.0, 1.0)
}

fn metadata_similarity(a: &Track, b: &Track) -> f32 {
    let same_artist = a
        .artists
        .iter()
        .any(|x| b.artists.iter().any(|y| x.eq_ignore_ascii_case(y)));
    let same_genre = a
        .genres
        .iter()
        .any(|x| b.genres.iter().any(|y| x.eq_ignore_ascii_case(y)));
    let same_album = !a.album_key.is_empty() && a.album_key == b.album_key;
    let year = match (a.year, b.year) {
        (0, _) | (_, 0) => 0.0,
        (x, y) => 1.0 - (x.abs_diff(y) as f32 / 20.0).min(1.0),
    };
    0.5 * if same_artist { 1.0 } else { 0.0 }
        + 0.3 * if same_genre { 1.0 } else { 0.0 }
        + 0.1 * if same_album { 1.0 } else { 0.0 }
        + 0.1 * year
}

fn usage_similarity(track: &Track) -> f32 {
    let love = if track.love > 0 { 1.0 } else { 0.0 };
    let play = track.play_count.clamp(0, 20) as f32 / 20.0;
    let skip = track.skip_count.clamp(0, 10) as f32 / 10.0;
    (0.5 * love + 0.3 * play - 0.2 * skip).clamp(0.0, 1.0)
}

fn similarity_score(
    target: &Track,
    target_analysis: Option<&TrackAnalysis>,
    candidate: &Track,
    candidate_analysis: Option<&TrackAnalysis>,
) -> f32 {
    let metadata = metadata_similarity(target, candidate);
    let usage = usage_similarity(candidate);
    match (target_analysis, candidate_analysis) {
        (Some(a), Some(b)) => {
            (0.6 * feature_similarity(a, b) + 0.25 * metadata + 0.15 * usage).clamp(0.0, 1.0)
        }
        _ => (0.7 * metadata + 0.3 * usage).clamp(0.0, 1.0),
    }
}

fn col_i64(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<i64> {
    match row.get_ref(idx)? {
        ValueRef::Null => Ok(0),
        ValueRef::Integer(v) => Ok(v),
        ValueRef::Real(v) => Ok(if v.is_finite() { v.round() as i64 } else { 0 }),
        ValueRef::Text(bytes) => Ok(std::str::from_utf8(bytes)
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map(|v| v.round() as i64)
            .unwrap_or(0)),
        ValueRef::Blob(_) => Ok(0),
    }
}

fn col_i32(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<i32> {
    Ok(col_i64(row, idx)?.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

fn col_u32(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u32> {
    Ok(col_i64(row, idx)?.clamp(0, u32::MAX as i64) as u32)
}

fn col_u64(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    Ok(col_i64(row, idx)?.max(0) as u64)
}

fn col_bool(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<bool> {
    Ok(col_i64(row, idx)? != 0)
}

fn col_opt_f64(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<Option<f64>> {
    match row.get_ref(idx)? {
        ValueRef::Null => Ok(None),
        ValueRef::Real(v) => Ok(if v.is_finite() { Some(v) } else { None }),
        ValueRef::Integer(v) => Ok(Some(v as f64)),
        ValueRef::Text(bytes) => Ok(std::str::from_utf8(bytes)
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())),
        ValueRef::Blob(_) => Ok(None),
    }
}

fn col_string(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<String> {
    match row.get_ref(idx)? {
        ValueRef::Null => Ok(String::new()),
        ValueRef::Text(bytes) => Ok(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Integer(v) => Ok(v.to_string()),
        ValueRef::Real(v) => Ok(v.to_string()),
        ValueRef::Blob(bytes) => Ok(String::from_utf8_lossy(bytes).into_owned()),
    }
}

fn col_opt_string(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<Option<String>> {
    match row.get_ref(idx)? {
        ValueRef::Null => Ok(None),
        ValueRef::Text(bytes) => Ok(Some(String::from_utf8_lossy(bytes).into_owned())),
        ValueRef::Integer(v) => Ok(Some(v.to_string())),
        ValueRef::Real(v) => Ok(Some(v.to_string())),
        ValueRef::Blob(bytes) => Ok(Some(String::from_utf8_lossy(bytes).into_owned())),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
