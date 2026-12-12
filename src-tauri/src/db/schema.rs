//! Legacy SQLite schema (Migrations 1–14, `PRAGMA user_version = 14`)
//! and multi-value column helpers.

use std::collections::HashSet;

use rusqlite::Connection;

use crate::db::DbResult;

pub const LEGACY_SCHEMA_VERSION: i32 = 14;
/// Schema version this build writes. Bump it with a `POST_LEGACY_MIGRATIONS` step.
pub const CURRENT_SCHEMA_VERSION: i32 = 17;
pub const COLUMN_VALUE_DELIMITER: char = ';';

pub(crate) type SchemaMigration = (i32, fn(&Connection) -> DbResult<()>);

/// Ordered, once-only steps for versions above 14.
const POST_LEGACY_MIGRATIONS: &[SchemaMigration] = &[
    (15, add_track_statistic_new_rating),
    (16, add_audio_hash_and_lyrics_store),
    (17, add_track_analysis),
];

/// Tracks the exact half-star rating (0..10); `Rating` only holds whole stars, so a
/// restored track used to round 4.5 stars up to 5.
fn add_track_statistic_new_rating(conn: &Connection) -> DbResult<()> {
    if !get_table_columns(conn, "TrackStatistic")?.contains("NewRating") {
        conn.execute_batch("ALTER TABLE TrackStatistic ADD COLUMN NewRating INTEGER;")?;
    }
    conn.execute_batch(
        "UPDATE TrackStatistic SET NewRating = COALESCE(Rating, 0) * 2 WHERE NewRating IS NULL;",
    )?;
    Ok(())
}

/// `AudioHash` is the path-independent identity for analysis and app-private
/// lyrics (the sync manifest's partial SHA-256); `Lyrics` keeps those lyrics on
/// platforms where a `.lrc` beside the track is not writable (Android).
fn add_audio_hash_and_lyrics_store(conn: &Connection) -> DbResult<()> {
    if !get_table_columns(conn, "Track")?.contains("AudioHash") {
        conn.execute_batch("ALTER TABLE Track ADD COLUMN AudioHash TEXT;")?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_track_audio_hash ON Track(AudioHash);
         CREATE TABLE IF NOT EXISTS Lyrics (
             AudioHash TEXT PRIMARY KEY,
             TrackPath TEXT NOT NULL DEFAULT '',
             Lrc TEXT NOT NULL,
             Source TEXT NOT NULL DEFAULT '',
             UpdatedAt INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_lyrics_path ON Lyrics(TrackPath);",
    )?;
    Ok(())
}

/// Local DSP results keyed by `AudioHash`, so a moved/renamed file keeps its
/// analysis. `FeaturesJson` holds the secondary scalars.
fn add_track_analysis(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS TrackAnalysis (
             AudioHash TEXT PRIMARY KEY,
             TrackPath TEXT NOT NULL DEFAULT '',
             FileSize INTEGER NOT NULL DEFAULT 0,
             FileMtime INTEGER NOT NULL DEFAULT 0,
             Bpm REAL NOT NULL DEFAULT 0,
             KeyRoot INTEGER NOT NULL DEFAULT 0,
             Mode TEXT NOT NULL DEFAULT '',
             Energy REAL NOT NULL DEFAULT 0,
             Arousal REAL NOT NULL DEFAULT 0,
             Valence REAL NOT NULL DEFAULT 0,
             MoodLabel TEXT NOT NULL DEFAULT '',
             MoodSource TEXT NOT NULL DEFAULT '',
             MoodConfidence REAL NOT NULL DEFAULT 0,
             FeaturesJson TEXT NOT NULL DEFAULT '{}',
             Sampled INTEGER NOT NULL DEFAULT 0,
             AnalyzerVersion INTEGER NOT NULL DEFAULT 0,
             AnalyzedAt INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_track_analysis_path ON TrackAnalysis(TrackPath);",
    )?;
    Ok(())
}

/// Initializes a new or existing SQLite connection with WAL mode,
/// foreign keys, busy timeout, and the full Migration 1–14 schema if not yet created.
pub fn initialize_database(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        PRAGMA temp_store = MEMORY;
        PRAGMA cache_size = -16000;
        PRAGMA mmap_size = 67108864;
        ",
    )?;

    let mut user_version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if user_version == 0 {
        conn.execute_batch(LEGACY_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", LEGACY_SCHEMA_VERSION)?;
        user_version = LEGACY_SCHEMA_VERSION;
    } else {
        // Ensure all tables/indexes exist even if an older legacy DB (< 14) is opened,
        // without clobbering existing data or breaking legacy reads.
        conn.execute_batch(LEGACY_SCHEMA_SQL)?;
        if user_version < LEGACY_SCHEMA_VERSION {
            ensure_legacy_columns(conn)?;
            conn.pragma_update(None, "user_version", LEGACY_SCHEMA_VERSION)?;
            user_version = LEGACY_SCHEMA_VERSION;
        }
    }

    if user_version > CURRENT_SCHEMA_VERSION {
        log::warn!(
            "Database schema v{user_version} is newer than this build (v{CURRENT_SCHEMA_VERSION}); leaving it untouched"
        );
        return Ok(());
    }
    let version = apply_schema_migrations(conn, user_version, POST_LEGACY_MIGRATIONS)?;
    debug_assert_eq!(
        version, CURRENT_SCHEMA_VERSION,
        "POST_LEGACY_MIGRATIONS must reach CURRENT_SCHEMA_VERSION"
    );

    Ok(())
}

/// Runs ordered once-only schema steps, stamping `user_version` atomically per step.
pub(crate) fn apply_schema_migrations(
    conn: &Connection,
    from_version: i32,
    migrations: &[SchemaMigration],
) -> DbResult<i32> {
    let mut version = from_version;
    for &(target_version, step) in migrations {
        if target_version <= version {
            continue;
        }
        let tx = conn.unchecked_transaction()?;
        step(&tx)?;
        tx.pragma_update(None, "user_version", target_version)?;
        tx.commit()?;
        version = target_version;
    }
    Ok(version)
}

/// Adds any columns introduced in Migrations 4–12 if an older legacy DB is opened.
fn ensure_legacy_columns(conn: &Connection) -> DbResult<()> {
    let existing_track_cols = get_table_columns(conn, "Track")?;
    let track_migrations: &[(&str, &str)] = &[
        ("AlbumKey2", "ALTER TABLE Track ADD COLUMN AlbumKey2 TEXT;"),
        ("AlbumKey3", "ALTER TABLE Track ADD COLUMN AlbumKey3 TEXT;"),
        ("NewRating", "ALTER TABLE Track ADD COLUMN NewRating INT;"),
        ("Composers", "ALTER TABLE Track ADD COLUMN Composers TEXT;"),
        ("Conductor", "ALTER TABLE Track ADD COLUMN Conductor TEXT;"),
        (
            "BeatsPerMinute",
            "ALTER TABLE Track ADD COLUMN BeatsPerMinute INT;",
        ),
        (
            "ReplayGainTrackGain",
            "ALTER TABLE Track ADD COLUMN ReplayGainTrackGain REAL;",
        ),
        (
            "ReplayGainTrackPeak",
            "ALTER TABLE Track ADD COLUMN ReplayGainTrackPeak REAL;",
        ),
        (
            "ReplayGainAlbumGain",
            "ALTER TABLE Track ADD COLUMN ReplayGainAlbumGain REAL;",
        ),
        (
            "ReplayGainAlbumPeak",
            "ALTER TABLE Track ADD COLUMN ReplayGainAlbumPeak REAL;",
        ),
        (
            "ArtistsKey",
            "ALTER TABLE Track ADD COLUMN ArtistsKey TEXT;",
        ),
    ];

    for (col, sql) in track_migrations {
        if !existing_track_cols.contains(*col) {
            conn.execute_batch(sql)?;
        }
    }

    let existing_album_art_cols = get_table_columns(conn, "AlbumArtwork")?;
    if !existing_album_art_cols.contains("IsManuallySet") {
        conn.execute_batch("ALTER TABLE AlbumArtwork ADD COLUMN IsManuallySet INTEGER DEFAULT 0;")?;
    }

    let existing_artist_art_cols = get_table_columns(conn, "ArtistArtwork")?;
    if !existing_artist_art_cols.contains("IsManuallySet") {
        conn.execute_batch(
            "ALTER TABLE ArtistArtwork ADD COLUMN IsManuallySet INTEGER DEFAULT 0;",
        )?;
    }

    Ok(())
}

fn get_table_columns(conn: &Connection, table: &str) -> DbResult<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .collect();
    Ok(cols)
}

const LEGACY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS Folder (
    FolderID INTEGER PRIMARY KEY AUTOINCREMENT,
    Path TEXT,
    SafePath TEXT,
    ShowInCollection INTEGER
);

CREATE TABLE IF NOT EXISTS Track (
    TrackID INTEGER PRIMARY KEY,
    Artists TEXT,
    Genres TEXT,
    AlbumTitle TEXT,
    AlbumArtists TEXT,
    AlbumKey TEXT,
    Path TEXT,
    SafePath TEXT,
    FileName TEXT,
    MimeType TEXT,
    FileSize INTEGER,
    BitRate INTEGER,
    SampleRate INTEGER,
    TrackTitle TEXT,
    TrackNumber INTEGER,
    TrackCount INTEGER,
    DiscNumber INTEGER,
    DiscCount INTEGER,
    Duration INTEGER,
    Year INTEGER,
    HasLyrics INTEGER,
    DateAdded INTEGER,
    DateFileCreated INTEGER,
    DateLastSynced INTEGER,
    DateFileModified INTEGER,
    NeedsIndexing INTEGER,
    NeedsAlbumArtworkIndexing INTEGER,
    IndexingSuccess INTEGER,
    IndexingFailureReason TEXT,
    Rating INTEGER,
    Love INTEGER,
    PlayCount INTEGER,
    SkipCount INTEGER,
    DateLastPlayed INTEGER,
    AlbumKey2 TEXT,
    AlbumKey3 TEXT,
    NewRating INT,
    Composers TEXT,
    Conductor TEXT,
    BeatsPerMinute INT,
    ReplayGainTrackGain REAL,
    ReplayGainTrackPeak REAL,
    ReplayGainAlbumGain REAL,
    ReplayGainAlbumPeak REAL,
    ArtistsKey TEXT
);

CREATE INDEX IF NOT EXISTS TrackPathIndex ON Track (Path);
CREATE INDEX IF NOT EXISTS TrackSafePathIndex ON Track (SafePath);
CREATE INDEX IF NOT EXISTS TrackAlbumKeyIndex ON Track (AlbumKey);

CREATE TABLE IF NOT EXISTS AlbumArtwork (
    AlbumArtworkID INTEGER PRIMARY KEY,
    AlbumKey TEXT,
    ArtworkID TEXT,
    IsManuallySet INTEGER DEFAULT 0
);

-- Every track row looks up its cover by AlbumKey; without this it is a full scan per track.
CREATE INDEX IF NOT EXISTS AlbumArtworkAlbumKeyIndex ON AlbumArtwork (AlbumKey);

CREATE TABLE IF NOT EXISTS ArtistArtwork (
    ArtistArtworkID INTEGER PRIMARY KEY,
    Artist TEXT,
    ArtworkID TEXT,
    IsManuallySet INTEGER DEFAULT 0
);

CREATE TABLE IF NOT EXISTS FolderTrack (
    FolderTrackID INTEGER PRIMARY KEY AUTOINCREMENT,
    FolderID INTEGER,
    TrackID INTEGER
);

-- The indexer checks links with (FolderID, TrackID); without these the commit degrades to O(N²).
CREATE INDEX IF NOT EXISTS FolderTrackFolderTrackIndex ON FolderTrack (FolderID, TrackID);
CREATE INDEX IF NOT EXISTS FolderTrackTrackIndex ON FolderTrack (TrackID);

CREATE TABLE IF NOT EXISTS RemovedTrack (
    TrackID INTEGER PRIMARY KEY,
    Path TEXT,
    SafePath TEXT,
    DateRemoved INTEGER
);

CREATE TABLE IF NOT EXISTS TrackStatistic (
    TrackStatisticID INTEGER PRIMARY KEY AUTOINCREMENT,
    Path TEXT,
    SafePath TEXT,
    Rating INTEGER,
    Love INTEGER,
    PlayCount INTEGER,
    SkipCount INTEGER,
    DateLastPlayed INTEGER
);

CREATE INDEX IF NOT EXISTS TrackStatisticSafePathIndex ON TrackStatistic (SafePath);

CREATE TABLE IF NOT EXISTS PlaylistSession (
    PlaylistPath TEXT PRIMARY KEY,
    LoopMode INTEGER,
    IsShuffled INTEGER
);

CREATE TABLE IF NOT EXISTS PlaylistSessionTrack (
    PlaylistPath TEXT,
    Path TEXT,
    OrderID INTEGER,
    IsPlayed INTEGER,
    FOREIGN KEY (PlaylistPath) REFERENCES PlaylistSession (PlaylistPath) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS PlaylistSessionTrackPlaylistPathIndex ON PlaylistSessionTrack (PlaylistPath);
"#;

/// Trims whitespace and trailing path separators (`/` and `\`) while preserving
/// filesystem roots (`/` or Windows drive roots like `C:\` / `C:/`).
pub fn trim_trailing_path_separators(path: &str) -> &str {
    let mut trimmed = path.trim();
    while trimmed.ends_with('/') || trimmed.ends_with('\\') {
        if trimmed.len() == 1 {
            break;
        }
        let bytes = trimmed.as_bytes();
        if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            break;
        }
        trimmed = &trimmed[..trimmed.len() - 1];
    }
    trimmed
}

/// Normalizes a filesystem path into legacy `SafePath`: lowercased, `.` and `..`
/// resolved lexically, path separators unified (`\` for Windows drive/UNC paths,
/// `/` otherwise), and trailing separators trimmed while preserving roots.
pub fn safe_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let bytes = trimmed.as_bytes();
    if (trimmed.starts_with("\\\\") || trimmed.starts_with("//")) && trimmed.len() > 2 {
        let after_slashes = &trimmed[2..];
        let mut segs = after_slashes.split(['/', '\\']).filter(|s| !s.is_empty());
        if let (Some(server), Some(share)) = (segs.next(), segs.next()) {
            let tail: Vec<&str> = segs.collect();
            let unc_root = format!("\\\\{}\\{}", server.to_lowercase(), share.to_lowercase());
            return join_normalized(&unc_root, true, '\\', &tail);
        }
        let raw_parts: Vec<&str> = after_slashes.split(['/', '\\']).collect();
        return join_normalized("\\\\", true, '\\', &raw_parts);
    }

    let (prefix, has_root, sep, rest) =
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive = (bytes[0] as char).to_ascii_lowercase();
            let rooted = matches!(bytes.get(2), Some(b'/' | b'\\'));
            if rooted {
                (format!("{drive}:\\"), true, '\\', &trimmed[3..])
            } else {
                (format!("{drive}:"), false, '\\', &trimmed[2..])
            }
        } else if trimmed.starts_with('/') || trimmed.starts_with('\\') {
            ("/".to_string(), true, '/', &trimmed[1..])
        } else {
            (String::new(), false, '/', trimmed)
        };

    let raw_parts: Vec<&str> = rest.split(['/', '\\']).collect();
    join_normalized(&prefix, has_root, sep, &raw_parts)
}

fn join_normalized(prefix: &str, has_root: bool, sep: char, raw_parts: &[&str]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(raw_parts.len());
    for seg in raw_parts {
        if seg.is_empty() || *seg == "." {
            continue;
        }
        if *seg == ".." {
            if let Some(last) = parts.last() {
                if last != ".." {
                    parts.pop();
                    continue;
                }
            }
            if !has_root {
                parts.push("..".to_string());
            }
            continue;
        }
        parts.push(seg.to_lowercase());
    }

    if parts.is_empty() {
        return if prefix.is_empty() {
            ".".to_string()
        } else {
            prefix.to_string()
        };
    }

    let mut out = String::from(prefix);
    if !out.is_empty() && !out.ends_with(sep) && !out.ends_with(':') {
        out.push(sep);
    }
    let sep_str = if sep == '\\' { "\\" } else { "/" };
    out.push_str(&parts.join(sep_str));
    out
}

/// Canonicalizes `path` while stripping the Windows `\\?\` verbatim prefix so
/// paths remain comparable with `safe_path` and SQLite rows.
pub(crate) fn canonicalize_clean(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let canon = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        let s = canon.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return Ok(std::path::PathBuf::from(format!(r"\\{rest}")));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return Ok(std::path::PathBuf::from(rest));
        }
    }
    Ok(canon)
}

/// Returns `true` if `file_safe_path` is equal to or located inside `folder_safe_path`,
/// enforcing a path separator boundary so sibling folders like `music` and `music2`
/// never falsely match.
pub fn is_path_under_folder(file_safe_path: &str, folder_safe_path: &str) -> bool {
    let file = safe_path(file_safe_path);
    let folder = safe_path(folder_safe_path);
    if file.is_empty() || folder.is_empty() {
        return false;
    }
    if file == folder {
        return true;
    }
    if folder.ends_with('/') || folder.ends_with('\\') {
        return file.starts_with(&folder);
    }
    if let Some(rest) = file.strip_prefix(&folder) {
        rest.starts_with('/') || rest.starts_with('\\')
    } else {
        false
    }
}

/// Parses a legacy `;`-delimited column (e.g., `;Artist A;;Artist B;` or `Artist A;Artist B`)
/// into a deduplicated list of trimmed non-empty values, preserving original casing & order.
pub fn parse_delimited(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for part in raw.split(COLUMN_VALUE_DELIMITER) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if seen.insert(lower) {
            out.push(trimmed.to_string());
        }
    }

    out
}

/// Formats values into legacy `;value1;;value2;` column representation.
pub fn format_delimited(values: &[String]) -> String {
    let cleaned: Vec<&str> = values
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .collect();
    if cleaned.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for val in cleaned {
        out.push(COLUMN_VALUE_DELIMITER);
        out.push_str(val);
        out.push(COLUMN_VALUE_DELIMITER);
    }
    out
}

/// `AlbumArtwork.AlbumKey` prefix for untagged files (no album tag), keyed by `SafePath`.
/// Keep in sync with the `'!track!'` SQL literals in `db/mod.rs`.
pub const PER_TRACK_ART_PREFIX: &str = "!track!";

/// Computes a deterministic legacy-compatible `AlbumKey` from album title and album artists.
/// Format mirrors the legacy schema: `;AlbumTitle;;AlbumArtist1;;AlbumArtist2;`.
pub fn compute_album_key(
    album_title: &str,
    album_artists: &[String],
    artists: &[String],
) -> String {
    let title = album_title.trim();
    if title.is_empty() {
        return String::new();
    }

    let key_artists: &[String] = if !album_artists.is_empty() {
        album_artists
    } else {
        artists
    };

    let mut parts = Vec::with_capacity(1 + key_artists.len());
    parts.push(title.to_string());
    for artist in key_artists {
        let a = artist.trim();
        if !a.is_empty() {
            parts.push(a.to_string());
        }
    }
    format_delimited(&parts)
}

/// Computes a deterministic 64-bit FNV-1a hex ID for cached artwork files without extra dependencies.
pub fn deterministic_artwork_id(prefix: &str, key: &str) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    for byte in key.to_lowercase().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{prefix}-{hash:016x}")
}
