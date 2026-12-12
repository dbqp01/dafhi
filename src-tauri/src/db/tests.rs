use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use image::{ImageBuffer, Rgb};
use rusqlite::params;

use crate::db::indexer::extract_and_save_cover_art;
use crate::db::schema::{
    apply_schema_migrations, compute_album_key, format_delimited, is_path_under_folder,
    parse_delimited, safe_path, CURRENT_SCHEMA_VERSION, LEGACY_SCHEMA_VERSION,
};
use crate::db::{
    migrate_legacy_layout_with_music, Database, Indexer, DB_FILE, LEGACY_APP_DIR,
    LEGACY_DAFHI_APP_DIR, LEGACY_DAFHI_DB_FILE, LEGACY_DB_FILE,
};
use crate::models::{
    AnalysisFeatures, BloomIntensity, LocalSyncPlan, ReplayGainMode, SyncProfile, SyncTrackStats,
    TrackAnalysis,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "ciacco_db_test_{label}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn initializes_legacy_schema_version_14_and_all_tables() {
    let tmp = unique_temp_dir("schema");
    let db = Database::open_at(tmp.clone()).expect("open db");

    {
        let conn = db.lock_conn().expect("lock");
        let version: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, CURRENT_SCHEMA_VERSION);

        let expected_tables = [
            "Folder",
            "Track",
            "AlbumArtwork",
            "ArtistArtwork",
            "FolderTrack",
            "RemovedTrack",
            "TrackStatistic",
            "PlaylistSession",
            "PlaylistSessionTrack",
            "Lyrics",
            "TrackAnalysis",
        ];

        for table in expected_tables {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    params![table],
                    |row| row.get(0),
                )
                .expect("check table");
            assert_eq!(exists, 1, "expected legacy table {table} to exist");
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn opens_legacy_v12_database_adds_columns_keeps_rows_and_bumps_version() {
    let tmp = unique_temp_dir("legacy_v12");

    // Real pre-v14 shape: Track lacks the migration 4-12 columns and the artwork
    // tables lack IsManuallySet. One row must survive the schema upgrade.
    {
        let conn = rusqlite::Connection::open(tmp.join(DB_FILE)).expect("create legacy db");
        conn.execute_batch(
            r#"
            CREATE TABLE Track (
                TrackID INTEGER PRIMARY KEY, Artists TEXT, Genres TEXT, AlbumTitle TEXT,
                AlbumArtists TEXT, AlbumKey TEXT, Path TEXT, SafePath TEXT, FileName TEXT,
                MimeType TEXT, FileSize INTEGER, BitRate INTEGER, SampleRate INTEGER,
                TrackTitle TEXT, TrackNumber INTEGER, TrackCount INTEGER, DiscNumber INTEGER,
                DiscCount INTEGER, Duration INTEGER, Year INTEGER, HasLyrics INTEGER,
                DateAdded INTEGER, DateFileCreated INTEGER, DateLastSynced INTEGER,
                DateFileModified INTEGER, NeedsIndexing INTEGER,
                NeedsAlbumArtworkIndexing INTEGER, IndexingSuccess INTEGER,
                IndexingFailureReason TEXT, Rating INTEGER, Love INTEGER, PlayCount INTEGER,
                SkipCount INTEGER, DateLastPlayed INTEGER
            );
            CREATE TABLE AlbumArtwork (
                AlbumArtworkID INTEGER PRIMARY KEY, AlbumKey TEXT, ArtworkID TEXT
            );
            CREATE TABLE ArtistArtwork (
                ArtistArtworkID INTEGER PRIMARY KEY, Artist TEXT, ArtworkID TEXT
            );
            INSERT INTO Track (
                TrackID, Artists, AlbumTitle, AlbumKey, Path, SafePath, FileName,
                TrackTitle, IndexingSuccess
            ) VALUES (
                1, ';Daft Punk;', 'Discovery', ';Discovery;;Daft Punk;',
                'C:\Music\One More Time.flac', 'c:\music\one more time.flac',
                'One More Time.flac', 'One More Time', 1
            );
            "#,
        )
        .expect("create legacy schema and row");
        conn.pragma_update(None, "user_version", 12)
            .expect("set legacy user_version");
    }

    let db = Database::open_at(tmp.clone()).expect("open legacy db");

    {
        let conn = db.lock_conn().expect("lock");
        let version: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, CURRENT_SCHEMA_VERSION);

        for column in [
            "AlbumKey2",
            "NewRating",
            "ReplayGainTrackGain",
            "ReplayGainTrackPeak",
            "ReplayGainAlbumGain",
            "ReplayGainAlbumPeak",
            "ArtistsKey",
            "AudioHash",
        ] {
            assert!(
                table_has_column(&conn, "Track", column),
                "Track.{column} was not added"
            );
        }
        assert!(table_has_column(&conn, "AlbumArtwork", "IsManuallySet"));
        assert!(table_has_column(&conn, "ArtistArtwork", "IsManuallySet"));

        let title: String = conn
            .query_row(
                "SELECT TrackTitle FROM Track WHERE TrackID = 1",
                [],
                |row| row.get(0),
            )
            .expect("legacy row survived the migration");
        assert_eq!(title, "One More Time");
    }

    // The migrated columns are now readable through the normal track query.
    let tracks = db.get_tracks(None).expect("query migrated tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "One More Time");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn parses_and_formats_semicolon_delimited_columns() {
    assert_eq!(
        parse_delimited(Some(";Daft Punk;;Pharrell Williams;")),
        vec!["Daft Punk", "Pharrell Williams"]
    );
    assert_eq!(
        parse_delimited(Some("Rock; Alternative ; rock ; ; Electronic")),
        vec!["Rock", "Alternative", "Electronic"]
    );
    assert!(parse_delimited(None).is_empty());
    assert!(parse_delimited(Some(";;")).is_empty());

    assert_eq!(
        format_delimited(&["Daft Punk".into(), "Nile Rodgers".into()]),
        ";Daft Punk;;Nile Rodgers;"
    );
    assert_eq!(
        compute_album_key("Discovery", &["Daft Punk".into()], &[]),
        ";Discovery;;Daft Punk;"
    );
}

#[test]
fn queries_legacy_db_tracks_albums_artists_genres_and_search() {
    let tmp = unique_temp_dir("legacy_queries");
    let db = Database::open_in_memory(tmp.clone(), tmp.join("Playlists")).expect("open mem db");

    // Seed rows in exact legacy format (including NULLs & ;...; delimiters).
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "INSERT INTO Track (
                TrackID, Artists, Genres, AlbumTitle, AlbumArtists, AlbumKey,
                Path, SafePath, FileName, MimeType, FileSize, BitRate, SampleRate,
                TrackTitle, TrackNumber, TrackCount, DiscNumber, DiscCount,
                Duration, Year, HasLyrics, DateAdded, IndexingSuccess, Rating, Love
            ) VALUES (
                1, ';Daft Punk;;Pharrell Williams;', ';Electronic;;Funk;', 'Random Access Memories',
                ';Daft Punk;', ';Random Access Memories;;Daft Punk;',
                'C:\\Music\\Get Lucky.flac', 'c:\\music\\get lucky.flac', 'Get Lucky.flac',
                'audio/flac', 40000000, 1000, 44100,
                'Get Lucky', 8, 13, 1, 1, 369000, 2013, 1, 1700000000000, 1, 4, 1
            )",
            [],
        )
        .expect("insert track 1");

        conn.execute(
            "INSERT INTO Track (
                TrackID, Artists, Genres, AlbumTitle, AlbumArtists, AlbumKey,
                Path, SafePath, FileName, MimeType, FileSize, BitRate, SampleRate,
                TrackTitle, TrackNumber, Duration, Year, DateAdded, IndexingSuccess
            ) VALUES (
                2, ';Daft Punk;', ';Electronic;', 'Random Access Memories',
                ';Daft Punk;', ';Random Access Memories;;Daft Punk;',
                'C:\\Music\\Instant Crush.flac', 'c:\\music\\instant crush.flac', 'Instant Crush.flac',
                'audio/flac', 35000000, 950, 44100,
                'Instant Crush', 5, 337000, 2013, 1700000001000, 1
            )",
            [],
        )
        .expect("insert track 2");

        conn.execute(
            "INSERT INTO AlbumArtwork (AlbumKey, ArtworkID, IsManuallySet)
             VALUES (';Random Access Memories;;Daft Punk;', 'album-ram-1234', 0)",
            [],
        )
        .expect("insert album art");

        conn.execute(
            "INSERT INTO ArtistArtwork (Artist, ArtworkID, IsManuallySet)
             VALUES ('Daft Punk', 'artist-dp-9999', 0)",
            [],
        )
        .expect("insert artist art");
    }

    // Tracks
    let tracks = db.get_tracks(None).expect("get_tracks");
    assert_eq!(tracks.len(), 2);
    // Ordered by AlbumTitle, DiscNumber, TrackNumber -> Track 5 before Track 8
    assert_eq!(tracks[0].title, "Instant Crush");
    assert_eq!(tracks[1].title, "Get Lucky");
    assert_eq!(tracks[1].artists, vec!["Daft Punk", "Pharrell Williams"]);
    assert_eq!(tracks[1].genres, vec!["Electronic", "Funk"]);
    let expected_cover = tmp
        .join("Cache")
        .join("CoverArt")
        .join("album-ram-1234.jpg")
        .to_string_lossy()
        .to_string();
    assert_eq!(
        tracks[1].artwork_id.as_deref(),
        Some(expected_cover.as_str())
    );

    // Albums grouped by AlbumKey
    let albums = db.get_albums(None).expect("get_albums");
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].title, "Random Access Memories");
    assert_eq!(albums[0].track_count, 2);
    assert_eq!(albums[0].duration_ms, 369000 + 337000);
    assert_eq!(
        albums[0].artwork_id.as_deref(),
        Some(expected_cover.as_str())
    );

    // Artists with semicolon splitting + ArtistArtwork lookup
    let artists = db.get_artists(None).expect("get_artists");
    assert_eq!(artists.len(), 2);
    let dp = artists
        .iter()
        .find(|a| a.name == "Daft Punk")
        .expect("Daft Punk");
    assert_eq!(dp.track_count, 2);
    assert_eq!(dp.album_count, 1);
    let expected_artist_art = tmp
        .join("Cache")
        .join("ArtistArt")
        .join("artist-dp-9999.jpg")
        .to_string_lossy()
        .to_string();
    assert_eq!(dp.artwork_id.as_deref(), Some(expected_artist_art.as_str()));

    let pharrell = artists
        .iter()
        .find(|a| a.name == "Pharrell Williams")
        .expect("Pharrell");
    assert_eq!(pharrell.track_count, 1);
    assert_eq!(pharrell.album_count, 1);
    assert_eq!(
        pharrell.artwork_id.as_deref(),
        Some(expected_cover.as_str()),
        "artist without ArtistArtwork falls back to the album cover"
    );

    // Genres
    let genres = db.get_genres().expect("get_genres");
    assert_eq!(genres.len(), 2);
    let electronic = genres
        .iter()
        .find(|g| g.name == "Electronic")
        .expect("Electronic");
    assert_eq!(electronic.track_count, 2);
    assert_eq!(electronic.album_count, 1);

    // One snapshot derives the same collection views from a single Track read.
    let snapshot = db.get_library_snapshot().expect("snapshot");
    assert_eq!(snapshot.tracks.len(), tracks.len());
    assert_eq!(snapshot.albums.len(), albums.len());
    assert_eq!(snapshot.artists.len(), artists.len());
    assert_eq!(snapshot.genres.len(), genres.len());
    assert_eq!(snapshot.folders.len(), db.get_folders().unwrap().len());
    assert!(snapshot.playlists.is_empty());

    // Instant Search
    assert_eq!(db.get_tracks(Some("pharrell")).unwrap().len(), 1);
    assert_eq!(db.get_tracks(Some("funk")).unwrap().len(), 1);
    assert_eq!(db.get_albums(Some("memories")).unwrap().len(), 1);
    assert_eq!(db.get_albums(Some("nonexistent")).unwrap().len(), 0);
    assert_eq!(db.get_artists(Some("daft")).unwrap().len(), 1);

    // Ratings & Love (UI scale is half-stars 0..10)
    db.set_track_rating(1, 5).expect("set rating");
    db.set_track_love(1, -1).expect("set love");
    let updated = db.get_track_by_id(1).expect("by id").expect("exists");
    assert_eq!(updated.rating, 5);
    assert_eq!(updated.love, -1);

    db.set_track_rating(1, 9).expect("set half-star rating");
    let updated = db.get_track_by_id(1).expect("by id").expect("exists");
    assert_eq!(
        updated.rating, 9,
        "ratings above 5 must survive a read-back"
    );
    let statistic_rating: i32 = db
        .lock_conn()
        .expect("lock")
        .query_row(
            "SELECT COALESCE(s.NewRating, -1) FROM TrackStatistic s
             JOIN Track t ON t.SafePath = s.SafePath WHERE t.TrackID = 1",
            [],
            |row| row.get(0),
        )
        .expect("statistic rating");
    assert_eq!(
        statistic_rating, 9,
        "half-star ratings must persist exactly in TrackStatistic"
    );

    db.set_track_rating(1, 10).expect("set full-star rating");
    let updated = db.get_track_by_id(1).expect("by id").expect("exists");
    assert_eq!(
        updated.rating, 10,
        "a 5-star rating must survive a read-back"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn reads_ansi_encoded_playlist_entries_instead_of_returning_empty() {
    let tmp = unique_temp_dir("ansi_playlist");
    let playlist_path = tmp.join("legacy.m3u");
    // 0xE9 ("é" in Windows-1252) is not valid UTF-8; the entries must still be listed.
    fs::write(
        &playlist_path,
        b"C:\\Music\\Caf\xe9.mp3\r\nC:\\Music\\Plain.mp3\r\n",
    )
    .expect("write ANSI playlist");

    let entries =
        crate::db::playlists::read_playlist_entries(&playlist_path).expect("read playlist");
    assert_eq!(entries.len(), 2);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn get_playlist_entries_rejects_paths_outside_the_playlists_folder() {
    let tmp = unique_temp_dir("playlist_guard");
    let playlists_dir = tmp.join("Playlists");
    let db = Database::open_in_memory(tmp.clone(), playlists_dir.clone()).expect("open mem db");

    fs::create_dir_all(&playlists_dir).expect("create playlists dir");
    let inside = playlists_dir.join("mix.m3u");
    fs::write(&inside, b"C:\\Music\\a.flac\r\n").expect("write playlist");
    let outside = tmp.join("notes.m3u");
    fs::write(&outside, b"C:\\Music\\b.flac\r\n").expect("write outside playlist");

    let entries = db
        .get_playlist_entries(&inside.to_string_lossy())
        .expect("read playlist inside folder");
    assert_eq!(entries.len(), 1);

    assert!(db.get_playlist_entries(&outside.to_string_lossy()).is_err());
    assert!(db
        .get_playlist_entries(&inside.with_extension("txt").to_string_lossy())
        .is_err());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn custom_playlists_round_trip_through_m3u8_files() {
    let tmp = unique_temp_dir("custom_playlists");
    let playlists_dir = tmp.join("Playlists");
    let db = Database::open_in_memory(tmp.clone(), playlists_dir.clone()).expect("open mem db");

    let created = db
        .create_custom_playlist(
            "Road trip",
            &[
                r"C:\Music\a.flac".to_string(),
                r"C:\Music\b.flac".to_string(),
            ],
            Some(1_700_000_000_000),
        )
        .expect("create custom playlist");
    assert!(created.path.ends_with("Road trip.m3u8"));
    assert!(std::path::Path::new(&created.path).is_file());
    assert_eq!(created.track_paths.len(), 2);
    // A supplied creation time (page migration, undo) survives the first write.
    assert_eq!(created.created_at, 1_700_000_000_000);

    let listed = db.get_custom_playlists().expect("list custom playlists");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Road trip");
    assert_eq!(listed[0].track_paths, created.track_paths);

    // The atomic rewrite must not turn an edit into a new creation time.
    let created_at = listed[0].created_at;
    db.set_custom_playlist_tracks(&created.path, &[r"C:\Music\b.flac".to_string()])
        .expect("rewrite custom playlist");
    assert_eq!(
        db.get_custom_playlists().expect("list")[0].created_at,
        created_at
    );

    // Scanned library playlists exclude the app-managed folder.
    assert!(db.get_playlists().expect("library playlists").is_empty());

    // The snapshot carries the same lists.
    assert_eq!(
        db.get_library_snapshot()
            .expect("snapshot")
            .custom_playlists
            .len(),
        1
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn rewriting_a_custom_playlist_preserves_extinf_and_header_comments() {
    let tmp = unique_temp_dir("custom_playlist_rewrite");
    let playlists_dir = tmp.join("Playlists");
    let db = Database::open_in_memory(tmp.clone(), playlists_dir.clone()).expect("open mem db");
    let dir = crate::db::playlists::custom_playlists_dir(&playlists_dir);
    fs::create_dir_all(&dir).expect("create custom dir");
    let path = dir.join("Mix.m3u8");
    fs::write(
        &path,
        "#EXTM3U\r\n#PLAYLIST:Mix\r\n#EXTINF:123,A\r\nC:\\Music\\a.flac\r\n#EXTINF:456,B\r\nC:\\Music\\b.flac\r\n",
    )
    .expect("write playlist");

    db.set_custom_playlist_tracks(
        &path.to_string_lossy(),
        &[
            r"C:\Music\b.flac".to_string(),
            r"C:\Music\c.flac".to_string(),
        ],
    )
    .expect("rewrite playlist");

    let content = fs::read_to_string(&path).expect("read rewritten playlist");
    assert!(content.contains("#PLAYLIST:Mix"));
    let extinf_b = content.find("#EXTINF:456,B").expect("kept EXTINF for b");
    let track_b = content.find(r"C:\Music\b.flac").expect("b present");
    assert!(extinf_b < track_b);
    assert!(!content.contains("#EXTINF:123,A"));
    assert!(content.contains(r"C:\Music\c.flac"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn custom_playlist_names_are_sanitized_and_duplicates_get_a_suffix() {
    let tmp = unique_temp_dir("custom_playlist_names");
    let playlists_dir = tmp.join("Playlists");
    let db = Database::open_in_memory(tmp.clone(), playlists_dir.clone()).expect("open mem db");

    let first = db
        .create_custom_playlist("Rock/Pop: hits?", &[], None)
        .expect("create");
    assert_eq!(first.name, "Rock-Pop- hits-");
    let second = db
        .create_custom_playlist("Rock/Pop: hits?", &[], None)
        .expect("create duplicate");
    assert_ne!(first.path, second.path);
    assert!(second.path.ends_with("Rock-Pop- hits- (2).m3u8"));
    assert!(db.create_custom_playlist("   ", &[], None).is_err());

    // Paths outside the app-managed folder are rejected.
    let outside = tmp.join("evil.m3u8");
    assert!(db
        .set_custom_playlist_tracks(&outside.to_string_lossy(), &[])
        .is_err());
    assert!(db
        .delete_custom_playlist(&outside.to_string_lossy())
        .is_err());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn renames_and_deletes_custom_playlists() {
    let tmp = unique_temp_dir("custom_playlist_rename");
    let playlists_dir = tmp.join("Playlists");
    let db = Database::open_in_memory(tmp.clone(), playlists_dir.clone()).expect("open mem db");

    let created = db
        .create_custom_playlist("Old", &[r"C:\Music\a.flac".to_string()], None)
        .expect("create");
    // Renaming to the current name must not produce an "Old (2)" copy.
    let same = db
        .rename_custom_playlist(&created.path, "Old")
        .expect("same-name rename");
    assert_eq!(same.path, created.path);

    let renamed = db
        .rename_custom_playlist(&created.path, "New name")
        .expect("rename");
    assert_eq!(renamed.name, "New name");
    assert!(!std::path::Path::new(&created.path).exists());
    assert_eq!(renamed.track_paths, created.track_paths);

    db.delete_custom_playlist(&renamed.path).expect("delete");
    assert!(db.get_custom_playlists().expect("list").is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn custom_playlist_json_uses_id_for_the_file_path() {
    // The IPC contract compiles even when the wire names drift, so pin the shape here.
    let playlist = crate::models::CustomPlaylist {
        name: "Mix".to_string(),
        path: r"C:\Music\Ciacco\Playlists\Ciacco\Mix.m3u8".to_string(),
        track_paths: vec![r"C:\Music\a.flac".to_string()],
        created_at: 42,
    };
    let json = serde_json::to_value(&playlist).expect("serialize playlist");
    assert_eq!(json["id"], serde_json::json!(playlist.path));
    assert!(json.get("path").is_none());
    assert_eq!(
        json["trackPaths"][0],
        serde_json::json!(playlist.track_paths[0])
    );
}

#[test]
fn persists_and_restores_settings() {
    let tmp = unique_temp_dir("settings");
    let db = Database::open_at(tmp.clone()).expect("open db");

    // Settings defaults + round-trip
    let defaults = db.load_settings().expect("load defaults");
    assert_eq!(defaults.theme, "dark");
    assert_eq!(defaults.onboarding_version, 0);
    // Fresh installs must get the accent/equalizer the frontend defaults assume.
    assert_eq!(defaults.accent_color, "#ededed");
    assert_eq!(defaults.fallback_accent_color, "#8a8a8a");
    assert!(defaults.follow_album_cover_color);
    assert_eq!(defaults.equalizer.preset, "Flat");
    assert!(!defaults.equalizer.enabled);
    assert_eq!(defaults.bloom_intensity, BloomIntensity::Intense);
    assert_eq!(defaults.local_sync_plan, LocalSyncPlan::Lite);
    assert_eq!(defaults.whisper_model_id, "");

    let mut custom = defaults;
    custom.theme = "light".into();
    custom.accent_color = "#ff5500".into();
    custom.follow_album_cover_color = true;
    db.save_settings(&custom).expect("save settings");

    let reloaded = db.load_settings().expect("reload settings");
    assert_eq!(reloaded.theme, "light");
    assert_eq!(reloaded.accent_color, "#ff5500");
    assert!(reloaded.follow_album_cover_color);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn partial_settings_file_keeps_defaults_for_missing_fields() {
    let tmp = unique_temp_dir("settings-partial");
    fs::create_dir_all(&tmp).expect("create app data dir");
    // Older settings files carry the original keys only; every newer field must
    // merge to the product defaults instead of failing or zeroing out.
    fs::write(
        crate::db::settings::settings_path(&tmp),
        r##"{
            "theme": "light",
            "accentColor": "#ff5500",
            "followAlbumCoverColor": true,
            "volume": 0.6,
            "enableDiscordRichPresence": true,
            "downloadLyricsOnline": true,
            "saveLyricsToLrc": true,
            "downloadArtistInformation": true,
            "gaplessPlayback": true
        }"##,
    )
    .expect("write partial settings");

    let db = Database::open_at(tmp.clone()).expect("open db");
    let merged = db.load_settings().expect("load merged settings");

    assert_eq!(merged.theme, "light");
    assert_eq!(merged.accent_color, "#ff5500");
    assert!(merged.follow_album_cover_color);
    assert_eq!(merged.equalizer.preset, "Flat");
    assert_eq!(merged.local_sync_plan, LocalSyncPlan::Lite);
    assert_eq!(merged.whisper_model_id, "");
    // Files written before onboarding existed must not show the tour again.
    assert_eq!(merged.onboarding_version, 1);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn incremental_indexer_scans_skips_unchanged_and_prunes_deleted() {
    let tmp = unique_temp_dir("indexer");
    let music_dir = tmp.join("Music");
    let album_dir = music_dir.join("TestAlbum");
    fs::create_dir_all(&album_dir).expect("create album dir");

    // Write a minimal valid 1-second silent PCM WAV file (44.1kHz, 16-bit mono).
    let wav_path = album_dir.join("01 - Silence.wav");
    write_minimal_wav(&wav_path);

    // Write a 600x400 cover.png to verify resizing to <= 360px JPEG.
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(600, 400, Rgb([20, 120, 220]));
    img.save(album_dir.join("cover.png"))
        .expect("save cover.png");

    let db = Database::open_at(tmp.clone()).expect("open db");
    let folder = db
        .add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    assert!(folder.show_in_collection);

    // Duplicate add returns same folder ID.
    let dup = db
        .add_folder(&music_dir.to_string_lossy().to_uppercase())
        .expect("dup add");
    assert_eq!(dup.id, folder.id);

    // A separator-variant spelling of the same path must also return the same folder.
    let sep_dup = db
        .add_folder(&music_dir.to_string_lossy().replace('\\', "/"))
        .expect("separator-variant add");
    assert_eq!(sep_dup.id, folder.id);

    let indexer = Indexer::new();
    let first_count = indexer.index_all_sync(&db).expect("first index");
    assert_eq!(first_count, 1);

    let tracks = db.get_tracks(None).expect("get_tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "01 - Silence");
    assert_eq!(tracks[0].mime_type, "audio/wav");

    // The folder cover was cached for the track's per-track album key.
    let cover_dir = tmp.join("Cache").join("CoverArt");
    assert_eq!(fs::read_dir(&cover_dir).expect("cover dir").count(), 1);

    // Second run should skip the unchanged file.
    let second_count = indexer.index_all_sync(&db).expect("second index");
    assert_eq!(second_count, 0);

    // Deleting the file should prune it on next scan.
    fs::remove_file(&wav_path).expect("remove wav");
    let third_count = indexer.index_all_sync(&db).expect("third index");
    assert_eq!(third_count, 0);
    assert!(db.get_tracks(None).expect("empty tracks").is_empty());

    // Pruning the last track also prunes its AlbumArtwork row and cached JPEG.
    {
        let conn = db.lock_conn().expect("lock");
        let art_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM AlbumArtwork", [], |row| row.get(0))
            .expect("art count");
        assert_eq!(art_count, 0);
    }
    assert_eq!(fs::read_dir(&cover_dir).expect("cover dir").count(), 0);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn extracts_and_resizes_folder_cover_art_to_max_360px_jpeg() {
    let tmp = unique_temp_dir("cover_art");
    let album_dir = tmp.join("Album");
    let cover_dir = tmp.join("Cache").join("CoverArt");
    fs::create_dir_all(&album_dir).expect("create album dir");

    let dummy_audio = album_dir.join("track.flac");
    fs::write(&dummy_audio, b"not-a-real-flac").expect("write dummy");

    // 600x400 PNG -> should be resized to 360x240 JPEG
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(600, 400, Rgb([20, 120, 220]));
    img.save(album_dir.join("folder.png"))
        .expect("save folder.png");

    let artwork_id =
        extract_and_save_cover_art(&dummy_audio, ";My Album;;My Artist;", &cover_dir, None)
            .expect("expected artwork id");

    let saved_path = cover_dir.join(format!("{artwork_id}.jpg"));
    assert!(
        saved_path.exists(),
        "expected cached JPEG at {saved_path:?}"
    );

    let decoded = image::open(&saved_path).expect("decode cached jpeg");
    assert!(decoded.width() <= 360 && decoded.height() <= 360);
    assert_eq!(decoded.width(), 360);
    assert_eq!(decoded.height(), 240);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn parallel_scan_indexes_eight_tracks_and_both_album_covers() {
    let tmp = unique_temp_dir("parallel_scan");
    let music_dir = tmp.join("Music");
    let album_a = music_dir.join("Album A");
    let album_b = music_dir.join("Album B");
    fs::create_dir_all(&album_a).expect("create album a");
    fs::create_dir_all(&album_b).expect("create album b");

    // 8 files force the scoped-thread scan branch; two albums force the parallel
    // artwork branch.
    for i in 1..=4 {
        write_minimal_wav(&album_a.join(format!("a{i}.wav")));
        write_minimal_wav(&album_b.join(format!("b{i}.wav")));
    }
    let cover: ImageBuffer<Rgb<u8>, Vec<u8>> =
        ImageBuffer::from_pixel(300, 300, Rgb([10, 200, 30]));
    cover.save(album_a.join("cover.png")).expect("save cover a");
    cover.save(album_b.join("cover.png")).expect("save cover b");

    let db = Database::open_at(tmp.clone()).expect("open db");
    db.add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    let indexer = Indexer::new();

    assert_eq!(indexer.index_all_sync(&db).expect("parallel index"), 8);
    let tracks = db.get_tracks(None).expect("get_tracks");
    assert_eq!(tracks.len(), 8);
    for track in &tracks {
        let artwork = track.artwork_id.as_deref().expect("artwork resolved");
        assert!(
            std::path::Path::new(artwork).is_file(),
            "expected cached cover at {artwork}"
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn coerces_sqlite_real_and_null_values_across_all_queries() {
    let tmp = unique_temp_dir("real_coercion");
    let db = Database::open_in_memory(tmp.clone(), tmp.join("Playlists")).expect("open mem db");

    // Simulate legacy better-sqlite3 rows where JS numbers are stored as SQLite REAL
    // (e.g. Duration = 243123.7, BitRate = 320.4, ProgressSeconds = 42.6, etc.).
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "INSERT INTO Folder (FolderID, Path, SafePath, ShowInCollection)
             VALUES (1, 'C:\\Music', 'c:\\music', 1.0)",
            [],
        )
        .expect("insert folder with real bool");

        conn.execute(
            "INSERT INTO Track (
                TrackID, Artists, Genres, AlbumTitle, AlbumArtists, AlbumKey,
                Path, SafePath, FileName, MimeType,
                FileSize, BitRate, SampleRate,
                TrackTitle, TrackNumber, TrackCount, DiscNumber, DiscCount,
                Duration, Year, HasLyrics,
                DateAdded, DateFileModified, DateLastPlayed,
                IndexingSuccess, Rating, Love, PlayCount, SkipCount,
                ReplayGainTrackGain, ReplayGainTrackPeak,
                ReplayGainAlbumGain, ReplayGainAlbumPeak
            ) VALUES (
                1, ';Boards of Canada;', ';Electronic;;Ambient;', 'Music Has the Right to Children',
                ';Boards of Canada;', ';Music Has the Right to Children;;Boards of Canada;',
                'C:\\Music\\Roygbiv.flac', 'c:\\music\\roygbiv.flac', 'Roygbiv.flac', 'audio/flac',
                25123456.8, 947.6, 44100.0,
                'Roygbiv', 7.0, 18.0, 1.0, 1.0,
                151456.7, 1998.0, 1.0,
                1700000000123.4, 1700000000999.6, 1700000055555.5,
                1, 4.6, 1.0, 12.4, 2.6,
                -6, 0.98, -5.5, 1
            )",
            [],
        )
        .expect("insert track with REAL columns");

        conn.execute(
            "INSERT INTO AlbumArtwork (AlbumKey, ArtworkID, IsManuallySet)
             VALUES (';Music Has the Right to Children;;Boards of Canada;', 'album-mhtrtc', 0.0)",
            [],
        )
        .expect("insert album art");

        conn.execute(
            "INSERT INTO ArtistArtwork (Artist, ArtworkID, IsManuallySet)
             VALUES ('Boards of Canada', 'artist-boc', 0.0)",
            [],
        )
        .expect("insert artist art");
    }

    // Folders
    let folders = db.get_folders().expect("get_folders");
    assert_eq!(folders.len(), 1);
    assert!(folders[0].show_in_collection);

    // Tracks (get_tracks, get_track_by_id, get_track_by_path, search)
    let tracks = db.get_tracks(None).expect("get_tracks with REALs");
    assert_eq!(tracks.len(), 1);
    let t = &tracks[0];
    assert_eq!(t.duration_ms, 151457);
    assert_eq!(t.bit_rate, 948);
    assert_eq!(t.sample_rate, 44100);
    assert_eq!(t.file_size, 25123457);
    assert_eq!(t.track_number, 7);
    assert_eq!(t.track_count, 18);
    assert_eq!(t.disc_number, 1);
    assert_eq!(t.disc_count, 1);
    assert_eq!(t.year, 1998);
    // Legacy rows store 0..5 stars; the wire format is half-stars 0..10 (4.6 -> 9).
    assert_eq!(t.rating, 9);
    assert_eq!(t.love, 1);
    assert_eq!(t.play_count, 12);
    assert_eq!(t.skip_count, 3);
    assert_eq!(t.date_added, 1700000000123);
    assert_eq!(t.date_last_played, 1700000055556);
    assert!(t.has_lyrics);
    assert_eq!(t.replay_gain_track_gain, Some(-6.0));
    assert_eq!(t.replay_gain_track_peak, Some(0.98));
    assert_eq!(t.replay_gain_album_gain, Some(-5.5));
    assert_eq!(t.replay_gain_album_peak, Some(1.0));

    assert!(db.get_track_by_id(1).expect("get_track_by_id").is_some());
    assert!(db
        .get_track_by_path("C:\\Music\\Roygbiv.flac")
        .expect("get_track_by_path")
        .is_some());

    // Albums, Artists, Genres, Search
    let albums = db.get_albums(None).expect("get_albums");
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].duration_ms, 151457);

    let artists = db.get_artists(None).expect("get_artists");
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0].name, "Boards of Canada");

    let genres = db.get_genres().expect("get_genres");
    assert_eq!(genres.len(), 2);

    assert_eq!(
        db.get_tracks(Some("roygbiv")).expect("search tracks").len(),
        1
    );
    assert_eq!(
        db.get_albums(Some("children"))
            .expect("search albums")
            .len(),
        1
    );
    assert_eq!(
        db.get_artists(Some("canada"))
            .expect("search artists")
            .len(),
        1
    );

    // Indexer internal helpers
    let index = db
        .load_existing_track_index()
        .expect("load_existing_track_index");
    let entry = index
        .get("c:\\music\\roygbiv.flac")
        .expect("indexed entry exists");
    assert_eq!(entry.date_file_modified, 1700000001000);
    assert_eq!(entry.file_size, 25123457);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn records_plays_skips_and_queries_recently_played_most_played_and_loved() {
    let tmp = unique_temp_dir("listening_stats");
    let db = Database::open_in_memory(tmp.clone(), tmp.join("Playlists")).expect("open mem db");

    {
        let conn = db.lock_conn().expect("lock");
        let seed_tracks = [
            (
                1,
                "Zebra Song",
                "C:\\Music\\zebra.flac",
                "c:\\music\\zebra.flac",
                1,
            ),
            (
                2,
                "alpha song",
                "C:\\Music\\alpha.flac",
                "c:\\music\\alpha.flac",
                1,
            ),
            (
                3,
                "Middle Track",
                "C:\\Music\\middle.flac",
                "c:\\music\\middle.flac",
                -1,
            ),
            (
                4,
                "Unplayed Track",
                "C:\\Music\\unplayed.flac",
                "c:\\music\\unplayed.flac",
                0,
            ),
        ];
        for (id, title, path, safe_path, love) in seed_tracks {
            conn.execute(
                "INSERT INTO Track (
                    TrackID, TrackTitle, Path, SafePath, FileName,
                    Duration, IndexingSuccess, Love, PlayCount, SkipCount, DateLastPlayed
                ) VALUES (?1, ?2, ?3, ?4, ?2, 180000, 1, ?5, 0, 0, 0)",
                params![id, title, path, safe_path, love],
            )
            .expect("insert track");
        }
        // Seed a TrackStatistic row for track 1 to verify sync.
        conn.execute(
            "INSERT INTO TrackStatistic (Path, SafePath, Rating, Love, PlayCount, SkipCount, DateLastPlayed)
             VALUES ('C:\\Music\\zebra.flac', 'c:\\music\\zebra.flac', 0, 1, 0, 0, 0)",
            [],
        )
        .expect("insert track statistic");
    }

    // Play track 1 twice, track 2 three times, track 3 once; skip track 1 and track 3.
    db.record_track_play(1).expect("play 1a");
    std::thread::sleep(std::time::Duration::from_millis(5));
    db.record_track_play(2).expect("play 2a");
    db.record_track_play(2).expect("play 2b");
    db.record_track_play(2).expect("play 2c");
    std::thread::sleep(std::time::Duration::from_millis(5));
    db.record_track_play(1).expect("play 1b");
    std::thread::sleep(std::time::Duration::from_millis(5));
    db.record_track_play(3).expect("play 3a");

    db.record_track_skip(1).expect("skip 1");
    db.record_track_skip(3).expect("skip 3a");
    db.record_track_skip(3).expect("skip 3b");

    // Verify Track columns updated.
    let t1 = db.get_track_by_id(1).unwrap().unwrap();
    assert_eq!(t1.play_count, 2);
    assert_eq!(t1.skip_count, 1);
    assert!(t1.date_last_played > 0);

    let t3 = db.get_track_by_id(3).unwrap().unwrap();
    assert_eq!(t3.play_count, 1);
    assert_eq!(t3.skip_count, 2);

    // Verify TrackStatistic row synced for track 1.
    {
        let conn = db.lock_conn().expect("lock");
        let (stat_plays, stat_skips, stat_last): (i32, i32, i64) = conn
            .query_row(
                "SELECT PlayCount, SkipCount, DateLastPlayed FROM TrackStatistic WHERE SafePath = 'c:\\music\\zebra.flac'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("query track statistic");
        assert_eq!(stat_plays, 2);
        assert_eq!(stat_skips, 1);
        assert_eq!(stat_last, t1.date_last_played);
    }

    // Recently played: Track 3 (latest), Track 1, Track 2 (Track 4 excluded because DateLastPlayed == 0).
    let recent = db.get_recently_played(10).expect("get_recently_played");
    let recent_ids: Vec<i64> = recent.iter().map(|t| t.id).collect();
    assert_eq!(recent_ids, vec![3, 1, 2]);
    assert_eq!(db.get_recently_played(2).unwrap().len(), 2);

    // Most played: Track 2 (3 plays), Track 1 (2 plays), Track 3 (1 play).
    let most = db.get_most_played(10).expect("get_most_played");
    let most_ids: Vec<i64> = most.iter().map(|t| t.id).collect();
    assert_eq!(most_ids, vec![2, 1, 3]);
    assert_eq!(db.get_most_played(2).unwrap().len(), 2);

    // Loved tracks: Love = 1 only, ordered by TrackTitle COLLATE NOCASE ASC -> "alpha song", "Zebra Song".
    let loved = db.get_loved_tracks().expect("get_loved_tracks");
    let loved_titles: Vec<&str> = loved.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(loved_titles, vec!["alpha song", "Zebra Song"]);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn loads_legacy_v2_settings_json_without_equalizer_or_crossfade() {
    let tmp = unique_temp_dir("legacy_v2_settings");
    let legacy_json = r##"{
        "theme": "light",
        "accentColor": "#2288ff",
        "followAlbumCoverColor": true,
        "volume": 0.6,
        "enableDiscordRichPresence": false,
        "downloadLyricsOnline": true,
        "saveLyricsToLrc": true,
        "downloadArtistInformation": true,
        "showVisualizer": true,
        "minimizeToTray": false,
        "closeToTray": false,
        "gaplessPlayback": true,
        "replayGainMode": "track"
    }"##;
    fs::write(tmp.join("v2-settings.json"), legacy_json).expect("write legacy v2 settings");

    let db = Database::open_at(tmp.clone()).expect("open db");
    let loaded = db.load_settings().expect("load settings");
    assert_eq!(loaded.theme, "light");
    assert_eq!(loaded.crossfade_seconds, 0);
    assert!(!loaded.equalizer.enabled);
    assert_eq!(loaded.equalizer.preset, "Flat");
    assert_eq!(loaded.equalizer.bands, [0.0; 10]);
    assert!(
        loaded.equalizer.loudness,
        "legacy settings default loudness on"
    );
    assert_eq!(loaded.replay_gain_mode, ReplayGainMode::Track);
    assert!(!loaded.sync_enabled, "LAN sync stays off by default");
    assert_eq!(loaded.sync_profile, SyncProfile::Original);
    assert_eq!(loaded.sync_port, 47_823);
    assert!(loaded.sync_token.is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn parent_and_child_folder_indexing_and_removal_preserves_covered_tracks() {
    let tmp = unique_temp_dir("parent_child_folders");
    let music_dir = tmp.join("Music");
    let child_dir = music_dir.join("idk");
    let other_dir = music_dir.join("other");
    fs::create_dir_all(&child_dir).expect("create child dir");
    fs::create_dir_all(&other_dir).expect("create other dir");

    let child_wav = child_dir.join("child_track.wav");
    let other_wav = other_dir.join("other_track.wav");
    write_minimal_wav(&child_wav);
    write_minimal_wav(&other_wav);

    let db = Database::open_at(tmp.clone()).expect("open db");
    let indexer = Indexer::new();

    // 1. Add child folder `Music/idk` with a trailing slash and index.
    let child_with_slash = format!(
        "{}{}",
        child_dir.to_string_lossy(),
        std::path::MAIN_SEPARATOR
    );
    let child_folder = db.add_folder(&child_with_slash).expect("add child folder");
    assert_eq!(child_folder.path, child_dir.to_string_lossy());
    // Re-adding without trailing slash returns the same folder ID.
    let child_dup = db
        .add_folder(&child_dir.to_string_lossy())
        .expect("re-add child folder");
    assert_eq!(child_dup.id, child_folder.id);

    assert_eq!(indexer.index_all_sync(&db).expect("index child"), 1);
    assert_eq!(db.get_tracks(None).expect("tracks after child").len(), 1);

    // 2. Add parent folder `Music` and reindex.
    let parent_folder = db
        .add_folder(&music_dir.to_string_lossy())
        .expect("add parent folder");
    assert_eq!(indexer.index_all_sync(&db).expect("index parent"), 1);

    let tracks = db.get_tracks(None).expect("tracks after parent");
    assert_eq!(tracks.len(), 2);

    // Both tracks must now be linked to `parent_folder` in FolderTrack.
    {
        let conn = db.lock_conn().expect("lock");
        let linked_to_parent: i64 = conn
            .query_row(
                "SELECT COUNT(DISTINCT TrackID) FROM FolderTrack WHERE FolderID = ?1",
                params![parent_folder.id],
                |row| row.get(0),
            )
            .expect("count parent links");
        assert_eq!(linked_to_parent, 2);
    }

    // 3. Remove child folder `Music/idk`: tracks under `Music/idk` must remain intact!
    db.remove_folder(child_folder.id)
        .expect("remove child folder");
    let remaining_tracks = db.get_tracks(None).expect("tracks after removing child");
    assert_eq!(remaining_tracks.len(), 2);
    assert!(remaining_tracks.iter().any(|t| t.title == "child_track"));
    assert!(remaining_tracks.iter().any(|t| t.title == "other_track"));

    // 4. Remove parent folder `Music`: now all tracks should be deleted.
    db.remove_folder(parent_folder.id)
        .expect("remove parent folder");
    assert!(db
        .get_tracks(None)
        .expect("tracks after removing parent")
        .is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn removing_a_folder_prunes_orphaned_album_artwork_and_cached_jpegs() {
    let tmp = unique_temp_dir("folder_art_prune");
    let music_dir = tmp.join("Music");
    for name in ["a", "b", "c"] {
        let dir = music_dir.join(name);
        fs::create_dir_all(&dir).expect("create album dir");
        write_minimal_wav(&dir.join(format!("{name}.wav")));
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(80, 80, Rgb([40, 90, 160]));
        img.save(dir.join("cover.png")).expect("save cover.png");
    }

    let db = Database::open_at(tmp.clone()).expect("open db");
    let mut folder_ids = Vec::new();
    for name in ["a", "b", "c"] {
        let folder = db
            .add_folder(&music_dir.join(name).to_string_lossy())
            .expect("add folder");
        folder_ids.push(folder.id);
    }
    Indexer::new().index_all_sync(&db).expect("index");

    let art_rows = |db: &Database| -> Vec<(String, String, i64)> {
        let conn = db.lock_conn().expect("lock");
        let mut stmt = conn
            .prepare(
                "SELECT AlbumKey, COALESCE(ArtworkID, ''), COALESCE(IsManuallySet, 0)
                 FROM AlbumArtwork",
            )
            .expect("prepare");
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .expect("query")
            .filter_map(Result::ok)
            .collect();
        rows
    };
    let art_for = |suffix: &str, rows: &[(String, String, i64)]| -> String {
        rows.iter()
            .find(|(key, _, _)| key.ends_with(suffix))
            .map(|(_, id, _)| id.clone())
            .expect("artwork row for track")
    };

    let before = art_rows(&db);
    let art_a = art_for("a.wav", &before);
    let art_b = art_for("b.wav", &before);
    let cover_dir = tmp.join("Cache").join("CoverArt");
    assert!(cover_dir.join(format!("{art_a}.jpg")).exists());
    assert!(cover_dir.join(format!("{art_b}.jpg")).exists());

    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "UPDATE AlbumArtwork SET IsManuallySet = 1 WHERE AlbumKey LIKE '%b.wav'",
            [],
        )
        .expect("mark manual artwork");
    }

    db.remove_folder(folder_ids[0]).expect("remove folder a");

    assert_eq!(db.get_tracks(None).expect("tracks").len(), 2);
    let after = art_rows(&db);
    assert!(
        !after.iter().any(|(key, _, _)| key.ends_with("a.wav")),
        "orphaned artwork row for folder A was not pruned"
    );
    let manual = after
        .iter()
        .find(|(key, _, _)| key.ends_with("b.wav"))
        .expect("manual artwork must survive");
    assert_eq!(manual.2, 1);
    assert!(after.iter().any(|(key, _, _)| key.ends_with("c.wav")));
    assert!(!cover_dir.join(format!("{art_a}.jpg")).exists());
    assert!(cover_dir.join(format!("{art_b}.jpg")).exists());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn schema_migrations_apply_once_and_stamp_user_version() {
    let tmp = unique_temp_dir("schema_migrations");
    let conn = rusqlite::Connection::open(tmp.join("ciacco.db")).expect("open conn");
    crate::db::schema::initialize_database(&conn).expect("init schema");

    let steps: [crate::db::schema::SchemaMigration; 1] = [(15, |conn| {
        conn.execute_batch("CREATE TABLE MigrationProbe (Value TEXT);")?;
        Ok(())
    })];

    let version =
        apply_schema_migrations(&conn, LEGACY_SCHEMA_VERSION, &steps).expect("apply migrations");
    assert_eq!(version, 15);
    let stored: i32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version");
    assert_eq!(stored, 15);

    // A second pass must skip the step: CREATE TABLE without IF NOT EXISTS would fail.
    let version = apply_schema_migrations(&conn, stored, &steps).expect("second pass");
    assert_eq!(version, 15);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn newer_schema_version_is_not_downgraded() {
    let tmp = unique_temp_dir("newer_schema");
    {
        let db = Database::open_at(tmp.clone()).expect("open db");
        db.lock_conn()
            .expect("lock")
            .pragma_update(None, "user_version", 99)
            .expect("stamp 99");
    }

    let db = Database::open_at(tmp.clone()).expect("reopen db");
    let version: i32 = db
        .lock_conn()
        .expect("lock")
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version");
    assert_eq!(version, 99, "a newer database must not be downgraded");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn sibling_folders_are_strictly_isolated_by_path_boundary() {
    assert_eq!(
        safe_path("C:\\Users\\You\\Music\\"),
        "c:\\users\\you\\music"
    );
    assert_eq!(safe_path("C:\\"), "c:\\");
    assert_eq!(safe_path("/"), "/");
    assert!(is_path_under_folder(
        "c:\\users\\you\\music\\idk\\song.flac",
        "c:\\users\\you\\music"
    ));
    assert!(!is_path_under_folder(
        "c:\\users\\you\\music2\\song.flac",
        "c:\\users\\you\\music"
    ));
    assert!(is_path_under_folder("/music/a.flac", "/"));
    assert!(is_path_under_folder("c:\\a.flac", "c:\\"));

    let tmp = unique_temp_dir("sibling_folders");
    let music_dir = tmp.join("Music");
    let music2_dir = tmp.join("Music2");
    fs::create_dir_all(&music_dir).expect("create Music");
    fs::create_dir_all(&music2_dir).expect("create Music2");

    let track1 = music_dir.join("in_music.wav");
    let track2 = music2_dir.join("in_music2.wav");
    write_minimal_wav(&track1);
    write_minimal_wav(&track2);

    let db = Database::open_at(tmp.clone()).expect("open db");
    let indexer = Indexer::new();

    let f_music = db
        .add_folder(&music_dir.to_string_lossy())
        .expect("add Music");
    let f_music2 = db
        .add_folder(&music2_dir.to_string_lossy())
        .expect("add Music2");

    assert_eq!(indexer.index_all_sync(&db).expect("index both"), 2);
    assert_eq!(db.get_tracks(None).expect("2 tracks").len(), 2);

    // Hide Music2 (ShowInCollection = 0): scanning Music must NOT prune Music2's track!
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "UPDATE Folder SET ShowInCollection = 0 WHERE FolderID = ?1",
            params![f_music2.id],
        )
        .expect("hide Music2");
    }
    assert_eq!(indexer.index_all_sync(&db).expect("reindex Music only"), 0);
    assert_eq!(db.get_tracks(None).expect("still 2 tracks").len(), 2);

    // Removing Music2 deletes only Music2's track, leaving Music's track intact.
    db.remove_folder(f_music2.id).expect("remove Music2");
    let remaining = db.get_tracks(None).expect("1 track remaining");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].title, "in_music");

    // Removing Music deletes Music's track.
    db.remove_folder(f_music.id).expect("remove Music");
    assert!(db.get_tracks(None).expect("0 tracks").is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn keeps_tracks_of_missing_folder_and_restores_stats_on_reinsert() {
    let tmp = unique_temp_dir("missing_folder");
    let music_dir = tmp.join("Music");
    fs::create_dir_all(&music_dir).expect("create music dir");
    let wav_path = music_dir.join("song.wav");
    write_minimal_wav(&wav_path);

    let db = Database::open_at(tmp.clone()).expect("open db");
    db.add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    let indexer = Indexer::new();
    indexer.index_all_sync(&db).expect("first index");
    let id = db.get_tracks(None).unwrap()[0].id;
    db.set_track_love(id, 1).expect("love");
    db.record_track_play(id).expect("play");

    // Folder disappears (unplugged drive): its track must survive the scan.
    let moved = tmp.join("Unplugged");
    fs::rename(&music_dir, &moved).expect("unplug");
    indexer.index_all_sync(&db).expect("index missing folder");
    assert_eq!(db.get_tracks(None).unwrap().len(), 1);
    fs::rename(&moved, &music_dir).expect("replug");

    // File really deleted, then re-added: new row gets love and play count back.
    fs::remove_file(&wav_path).expect("remove wav");
    indexer.index_all_sync(&db).expect("prune");
    assert!(db.get_tracks(None).unwrap().is_empty());
    write_minimal_wav(&wav_path);
    indexer.index_all_sync(&db).expect("reindex");
    let tracks = db.get_tracks(None).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].love, 1);
    assert_eq!(tracks[0].play_count, 1);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn audio_hash_follows_the_recording_and_keeps_its_app_private_lyrics() {
    let tmp = unique_temp_dir("audio_hash");
    let music_dir = tmp.join("Music");
    fs::create_dir_all(&music_dir).expect("create music dir");
    let wav_path = music_dir.join("hash.wav");
    write_minimal_wav(&wav_path);

    let db = Database::open_at(tmp.clone()).expect("open db");
    db.add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    Indexer::new().index_all_sync(&db).expect("index");

    let track = db.get_tracks(None).expect("tracks").remove(0);
    let hash = db
        .get_audio_hash(track.id)
        .expect("hash")
        .expect("indexer computed the audio hash");
    assert_eq!(
        hash,
        crate::sync::manifest::compute_partial_sha256(&wav_path).expect("expected hash")
    );

    // Rows indexed before v16 have no hash; the background backfill restores it.
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute("UPDATE Track SET AudioHash = NULL", [])
            .expect("clear hash");
    }
    assert_eq!(db.backfill_audio_hashes().expect("backfill"), 1);
    assert_eq!(
        db.get_audio_hash(track.id).expect("hash").as_deref(),
        Some(hash.as_str())
    );

    db.save_app_lyrics(
        &hash,
        &wav_path.to_string_lossy(),
        "[00:01.00]Hola\n",
        "lrclib",
    )
    .expect("save lyrics");

    // Moving the file to another folder changes the path but not the recording:
    // the hash and its lyrics must still resolve.
    let moved_dir = tmp.join("Renamed");
    fs::create_dir_all(&moved_dir).expect("create renamed dir");
    let moved = moved_dir.join("hash.wav");
    fs::rename(&wav_path, &moved).expect("move file");
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "UPDATE Track SET Path = ?1, SafePath = ?2 WHERE TrackID = ?3",
            params![
                moved.to_string_lossy(),
                safe_path(&moved.to_string_lossy()),
                track.id
            ],
        )
        .expect("repoint track");
    }

    let stored = db
        .get_app_lyrics(&hash)
        .expect("app lyrics")
        .expect("lyrics survive the rename");
    assert_eq!(stored.lrc, "[00:01.00]Hola\n");
    assert_eq!(stored.source, "lrclib");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn backfill_audio_hashes_does_not_retry_unreadable_paths() {
    let tmp = unique_temp_dir("audio_hash_missing");
    let missing = tmp.join("missing.wav");

    let db = Database::open_at(tmp.clone()).expect("open db");
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "INSERT INTO Track (Path, SafePath, FileName, TrackTitle, AudioHash)
             VALUES (?1, ?2, 'missing.wav', 'Missing', NULL)",
            params![
                missing.to_string_lossy(),
                safe_path(&missing.to_string_lossy())
            ],
        )
        .expect("insert missing track");
    }

    // The failed read stamps '' and the row must not come back in the next batch.
    assert_eq!(db.backfill_audio_hashes().expect("backfill"), 0);
    let hash: Option<String> = {
        let conn = db.lock_conn().expect("lock");
        conn.query_row(
            "SELECT AudioHash FROM Track WHERE FileName = 'missing.wav'",
            [],
            |row| row.get(0),
        )
        .expect("read hash")
    };
    assert_eq!(hash.as_deref(), Some(""));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn stores_analyses_by_hash_and_ranks_similar_tracks() {
    let tmp = unique_temp_dir("analysis");
    let music_dir = tmp.join("Music");
    fs::create_dir_all(&music_dir).expect("create music dir");
    write_minimal_wav(&music_dir.join("a.wav"));
    write_minimal_wav(&music_dir.join("b.wav"));

    let db = Database::open_at(tmp.clone()).expect("open db");
    db.add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    Indexer::new().index_all_sync(&db).expect("index");
    let tracks = db.get_tracks(None).expect("tracks");
    assert_eq!(tracks.len(), 2);
    let a = tracks
        .iter()
        .find(|track| track.file_name == "a.wav")
        .expect("a.wav");
    let b = tracks
        .iter()
        .find(|track| track.file_name == "b.wav")
        .expect("b.wav");
    db.set_audio_hash(a.id, "hash-a").expect("hash a");
    db.set_audio_hash(b.id, "hash-b").expect("hash b");

    let analysis = TrackAnalysis {
        audio_hash: "hash-a".into(),
        track_path: a.path.clone(),
        file_size: a.file_size as i64,
        file_mtime: 1,
        bpm: 92.0,
        key_root: 9,
        mode: "minor".into(),
        key: "A minor".into(),
        energy: 0.31,
        valence: 0.42,
        arousal: 0.5,
        mood_label: "melancólico".into(),
        mood_source: "dsp".into(),
        mood_confidence: 0.4,
        sampled: false,
        analyzer_version: 1,
        analyzed_at: 123,
        features: AnalysisFeatures {
            spectral_centroid: 800.0,
            ..Default::default()
        },
    };
    db.save_track_analysis(&analysis).expect("save analysis");
    let loaded = db
        .get_track_analysis("hash-a")
        .expect("load")
        .expect("analysis");
    assert_eq!(loaded.key, "A minor");
    assert_eq!(loaded.mood_label, "melancólico");
    assert_eq!(loaded.features.spectral_centroid, 800.0);
    assert!(db.get_track_analysis("missing").expect("missing").is_none());

    let mut updated = analysis.clone();
    updated.bpm = 120.0;
    updated.mood_label = "alegre".into();
    db.save_track_analysis(&updated).expect("update analysis");
    assert_eq!(
        db.get_track_analysis("hash-a")
            .expect("reload")
            .unwrap()
            .bpm,
        120.0
    );

    let mut second = updated.clone();
    second.audio_hash = "hash-b".into();
    second.track_path = b.path.clone();
    db.save_track_analysis(&second)
        .expect("save second analysis");

    let similar = db.find_similar_tracks(a.id, 10).expect("similar");
    assert_eq!(similar.len(), 1);
    assert_eq!(similar[0].track.id, b.id);
    assert!(similar[0].score > 0.0);

    let _ = fs::remove_dir_all(&tmp);
}

fn table_has_column(conn: &rusqlite::Connection, table: &str, column: &str) -> bool {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("table_info");
    let names: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .expect("column names")
        .filter_map(Result::ok)
        .collect();
    names.iter().any(|name| name == column)
}

fn write_minimal_wav(path: &PathBuf) {
    let sample_rate: u32 = 44100;
    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let num_samples: u32 = 4410; // 100ms
    let data_size = num_samples * (num_channels as u32) * (bits_per_sample as u32 / 8);
    let chunk_size = 36 + data_size;
    let byte_rate = sample_rate * (num_channels as u32) * (bits_per_sample as u32 / 8);
    let block_align = num_channels * (bits_per_sample / 8);

    let mut bytes = Vec::with_capacity((44 + data_size) as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&chunk_size.to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&num_channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&bits_per_sample.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    bytes.resize((44 + data_size) as usize, 0u8);

    fs::write(path, bytes).expect("write wav");
}

#[test]
fn migrates_legacy_app_data_layout() {
    let root = unique_temp_dir("migrate_legacy");
    let legacy = root.join(LEGACY_APP_DIR);
    fs::create_dir_all(&legacy).expect("create legacy dir");
    fs::write(legacy.join(LEGACY_DB_FILE), b"legacy-db").expect("legacy db");
    fs::write(legacy.join(format!("{LEGACY_DB_FILE}-wal")), b"wal").expect("legacy wal");
    fs::write(legacy.join("v2-settings.json"), b"{}").expect("legacy settings");

    let music = root.join("Music");
    let legacy_playlists = music.join(LEGACY_APP_DIR).join("Playlists");
    fs::create_dir_all(&legacy_playlists).expect("create legacy playlists");
    fs::write(legacy_playlists.join("mix.m3u"), b"#EXTM3U\n").expect("playlist");

    let app_data = root.join("Ciacco");
    migrate_legacy_layout_with_music(&app_data, Some(&music));

    assert_eq!(
        fs::read(app_data.join(DB_FILE)).expect("migrated db"),
        b"legacy-db"
    );
    assert!(app_data.join(format!("{DB_FILE}-wal")).is_file());
    assert!(app_data.join("v2-settings.json").is_file());
    assert!(music
        .join("Ciacco")
        .join("Playlists")
        .join("mix.m3u")
        .is_file());
    // The legacy install must stay usable by the original upstream app.
    assert!(legacy.join(LEGACY_DB_FILE).is_file());
    assert!(legacy_playlists.join("mix.m3u").is_file());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrates_dafhi_app_data_and_playlists_to_ciacco() {
    let root = unique_temp_dir("migrate_dafhi");
    let dafhi_dir = root.join(LEGACY_DAFHI_APP_DIR);
    fs::create_dir_all(dafhi_dir.join("Cache").join("CoverArt")).expect("create cover cache");
    fs::write(dafhi_dir.join(LEGACY_DAFHI_DB_FILE), b"dafhi-db").expect("dafhi db");
    fs::write(
        dafhi_dir.join(format!("{LEGACY_DAFHI_DB_FILE}-wal")),
        b"dafhi-wal",
    )
    .expect("dafhi wal");
    fs::write(dafhi_dir.join("v2-settings.json"), br#"{"theme":"dark"}"#).expect("settings");
    fs::write(
        dafhi_dir.join("Cache").join("CoverArt").join("cover1.jpg"),
        b"jpeg-bytes",
    )
    .expect("cover art");

    // Also include older Dopamine install to verify Dafhi takes precedence.
    let dopamine_dir = root.join(LEGACY_APP_DIR);
    fs::create_dir_all(&dopamine_dir).expect("create dopamine dir");
    fs::write(dopamine_dir.join(LEGACY_DB_FILE), b"older-dopamine-db").expect("dopamine db");

    let music = root.join("Music");
    let dafhi_playlists = music.join(LEGACY_DAFHI_APP_DIR).join("Playlists");
    let dafhi_custom = dafhi_playlists.join(LEGACY_DAFHI_APP_DIR);
    fs::create_dir_all(&dafhi_custom).expect("create custom playlists");
    fs::write(dafhi_playlists.join("External.m3u8"), b"#EXTM3U\n").expect("external pl");
    fs::write(
        dafhi_custom.join("Mix.m3u8"),
        b"#EXTM3U\n#DAFHI-CREATED:1700000000000\nC:\\Music\\song.flac\n",
    )
    .expect("custom pl");

    let app_data = root.join("Ciacco");
    migrate_legacy_layout_with_music(&app_data, Some(&music));

    assert_eq!(
        fs::read(app_data.join(DB_FILE)).expect("migrated ciacco db"),
        b"dafhi-db"
    );
    assert!(app_data.join(format!("{DB_FILE}-wal")).is_file());
    assert_eq!(
        fs::read(app_data.join("v2-settings.json")).expect("migrated settings"),
        br#"{"theme":"dark"}"#
    );
    assert_eq!(
        fs::read(app_data.join("Cache").join("CoverArt").join("cover1.jpg")).expect("migrated art"),
        b"jpeg-bytes"
    );

    let ciacco_playlists = music.join("Ciacco").join("Playlists");
    assert!(ciacco_playlists.join("External.m3u8").is_file());
    assert!(ciacco_playlists.join("Ciacco").join("Mix.m3u8").is_file());
    assert!(!ciacco_playlists.join(LEGACY_DAFHI_APP_DIR).exists());

    // Legacy Dafhi directory and playlists remain untouched.
    assert!(dafhi_dir.join(LEGACY_DAFHI_DB_FILE).is_file());
    assert!(dafhi_custom.join("Mix.m3u8").is_file());

    // Re-running once Ciacco.db exists must be a no-op and preserve existing Ciacco data.
    fs::write(app_data.join(DB_FILE), b"ciacco-live-db").expect("overwrite live db");
    migrate_legacy_layout_with_music(&app_data, Some(&music));
    assert_eq!(
        fs::read(app_data.join(DB_FILE)).expect("live db preserved"),
        b"ciacco-live-db"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrates_in_place_dafhi_db_and_custom_playlists_for_android_upgrades() {
    let root = unique_temp_dir("migrate_inplace");
    let app_data = root.join("app_data");
    fs::create_dir_all(app_data.join("Playlists").join(LEGACY_DAFHI_APP_DIR))
        .expect("create android playlists");
    fs::write(app_data.join(LEGACY_DAFHI_DB_FILE), b"android-dafhi-db").expect("dafhi db");
    fs::write(
        app_data
            .join("Playlists")
            .join(LEGACY_DAFHI_APP_DIR)
            .join("Favorites.m3u8"),
        b"#EXTM3U\n#DAFHI-CREATED:1700000000000\n/storage/emulated/0/Music/a.flac\n",
    )
    .expect("android playlist");

    migrate_legacy_layout_with_music(&app_data, None);

    assert_eq!(
        fs::read(app_data.join(DB_FILE)).expect("migrated in-place db"),
        b"android-dafhi-db"
    );
    let custom_dir = app_data.join("Playlists").join("Ciacco");
    assert!(custom_dir.join("Favorites.m3u8").is_file());
    assert!(!app_data
        .join("Playlists")
        .join(LEGACY_DAFHI_APP_DIR)
        .exists());

    let loaded = crate::db::playlists::list_custom_playlists(&app_data.join("Playlists"))
        .expect("list migrated custom playlists");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "Favorites");
    assert_eq!(loaded[0].created_at, 1_700_000_000_000);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn migrates_and_merges_legacy_playlists_when_target_dirs_already_exist_empty() {
    let root = unique_temp_dir("migrate_merge_empty");
    let music = root.join("Music");
    let dafhi_playlists = music.join(LEGACY_DAFHI_APP_DIR).join("Playlists");
    let dafhi_custom = dafhi_playlists.join(LEGACY_DAFHI_APP_DIR);
    fs::create_dir_all(&dafhi_custom).expect("create legacy playlists");
    fs::write(dafhi_playlists.join("External.m3u8"), b"#EXTM3U\n").expect("external");
    fs::write(
        dafhi_custom.join("Mix.m3u8"),
        b"#EXTM3U\n#DAFHI-CREATED:1700000000000\nC:\\Music\\a.flac\n",
    )
    .expect("custom");

    // Pre-create empty target directories before migration runs.
    let ciacco_playlists = music.join("Ciacco").join("Playlists");
    fs::create_dir_all(ciacco_playlists.join("Ciacco")).expect("precreate empty target");

    let app_data = root.join("Ciacco");
    fs::create_dir_all(app_data.join("Playlists").join("Ciacco")).expect("precreate app playlists");
    // Simulate Ciacco.db already existing while Playlists dirs are still empty.
    fs::write(app_data.join(DB_FILE), b"existing-db").expect("db");

    migrate_legacy_layout_with_music(&app_data, Some(&music));

    assert!(ciacco_playlists.join("External.m3u8").is_file());
    assert!(ciacco_playlists.join("Ciacco").join("Mix.m3u8").is_file());
    assert!(!ciacco_playlists.join(LEGACY_DAFHI_APP_DIR).exists());

    // Merging into an already-populated Ciacco subdir preserves existing files.
    fs::create_dir_all(app_data.join("Playlists").join(LEGACY_DAFHI_APP_DIR)).unwrap();
    fs::write(
        app_data
            .join("Playlists")
            .join(LEGACY_DAFHI_APP_DIR)
            .join("Mix.m3u8"),
        b"legacy-overwrite-attempt",
    )
    .unwrap();
    fs::write(
        app_data
            .join("Playlists")
            .join(LEGACY_DAFHI_APP_DIR)
            .join("NewOne.m3u8"),
        b"#EXTM3U\n",
    )
    .unwrap();
    fs::write(
        app_data.join("Playlists").join("Ciacco").join("Mix.m3u8"),
        b"keep-existing",
    )
    .unwrap();

    migrate_legacy_layout_with_music(&app_data, Some(&music));
    assert_eq!(
        fs::read(app_data.join("Playlists").join("Ciacco").join("Mix.m3u8")).unwrap(),
        b"keep-existing"
    );
    assert!(app_data
        .join("Playlists")
        .join("Ciacco")
        .join("NewOne.m3u8")
        .is_file());
    assert!(!app_data
        .join("Playlists")
        .join(LEGACY_DAFHI_APP_DIR)
        .exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_folder_reenables_hidden_folder_in_collection() {
    let tmp = unique_temp_dir("reenable_folder");
    let music_dir = tmp.join("Music");
    fs::create_dir_all(&music_dir).expect("create music dir");

    let db = Database::open_at(tmp.clone()).expect("open db");
    let folder = db
        .add_folder(&music_dir.to_string_lossy())
        .expect("add folder");
    assert!(folder.show_in_collection);

    {
        let conn = db.lock_conn().expect("lock conn");
        conn.execute(
            "UPDATE Folder SET ShowInCollection = 0 WHERE FolderID = ?1",
            rusqlite::params![folder.id],
        )
        .expect("hide folder");
    }

    let hidden = db.get_folders().expect("get folders");
    assert!(!hidden[0].show_in_collection);

    let readded = db
        .add_folder(&music_dir.to_string_lossy())
        .expect("re-add folder");
    assert_eq!(readded.id, folder.id);
    assert!(readded.show_in_collection);

    let folders = db.get_folders().expect("get folders after re-add");
    assert!(folders[0].show_in_collection);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn safe_path_and_containment_block_dotdot_traversal_and_normalize_separators() {
    assert_eq!(
        safe_path("C:/Users\\You/./Music\\"),
        "c:\\users\\you\\music"
    );
    assert_eq!(safe_path("C:/"), "c:\\");
    assert_eq!(safe_path("/music/./sub/../song.flac/"), "/music/song.flac");
    assert_eq!(safe_path("/../../etc/passwd"), "/etc/passwd");
    assert_eq!(
        safe_path("C:\\Music\\..\\..\\secret.flac"),
        "c:\\secret.flac"
    );
    assert_eq!(
        safe_path("//Server/Share/Music/../a.flac"),
        "\\\\server\\share\\a.flac"
    );
    assert_eq!(safe_path("   "), "");

    // Traversal out of configured folder must be rejected.
    assert!(!is_path_under_folder(
        "C:\\Music\\..\\..\\secret.flac",
        "C:\\Music"
    ));
    assert!(!is_path_under_folder(
        "/storage/emulated/0/Music/../../secret.flac",
        "/storage/emulated/0/Music"
    ));
    assert!(!is_path_under_folder(
        "C:\\Music\\sub\\..\\..\\Music2\\song.flac",
        "C:\\Music"
    ));
    assert!(!is_path_under_folder("music/../../secret.flac", "music"));

    // Mixed separators and in-bounds dot/dotdot segments must succeed.
    assert!(is_path_under_folder(
        "C:/Users/You/Music/./sub/../song.flac",
        "C:\\Users\\You\\Music\\"
    ));
    assert!(is_path_under_folder(
        "\\\\Server\\Share\\Music\\a.flac",
        "//server/share/music"
    ));
    assert!(is_path_under_folder(
        "/storage/emulated/0/Music/Sub/../track.flac",
        "/storage/emulated/0/Music"
    ));
}

#[test]
fn sync_stats_merge_keeps_local_progress() {
    let tmp = unique_temp_dir("sync_stats_merge");
    let db = Database::open_at(tmp.clone()).expect("open db");
    let path = "C:\\Music\\Artist\\Track.flac";
    let sp = safe_path(path);
    {
        let conn = db.lock_conn().expect("lock");
        conn.execute(
            "INSERT INTO Track (
                TrackID, Artists, AlbumTitle, AlbumKey, Path, SafePath, FileName,
                TrackTitle, IndexingSuccess, Rating, NewRating, Love, PlayCount,
                SkipCount, DateLastPlayed
            ) VALUES (
                1, ';Artist;', 'Album', ';Album;;Artist;', ?1, ?2, 'Track.flac',
                'Track', 1, 2, 4, 1, 10, 3, 5000
            )",
            params![path, sp],
        )
        .expect("insert track");
    }

    let lower = vec![(
        path.to_string(),
        SyncTrackStats {
            rating: 2,
            love: 0,
            play_count: 1,
            skip_count: 0,
            date_last_played: 1000,
        },
    )];
    assert_eq!(db.apply_sync_stats_snapshot(&lower).expect("apply"), 1);

    let higher = vec![(
        path.to_string(),
        SyncTrackStats {
            rating: 5,
            love: 1,
            play_count: 12,
            skip_count: 4,
            date_last_played: 9000,
        },
    )];
    assert_eq!(db.apply_sync_stats_snapshot(&higher).expect("apply"), 1);

    let conn = db.lock_conn().expect("lock");
    let row: (i32, i32, i32, i32, i32, i64) = conn
        .query_row(
            "SELECT Rating, NewRating, Love, PlayCount, SkipCount, DateLastPlayed
             FROM Track WHERE TrackID = 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .expect("read merged stats");
    assert_eq!(row, (3, 5, 1, 12, 4, 9000));
    drop(conn);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn legacy_settings_without_bloom_intensity_defaults_to_intense() {
    let legacy_json = r##"{
        "theme": "dark",
        "accentColor": "#ededed",
        "followAlbumCoverColor": true,
        "volume": 0.5,
        "enableDiscordRichPresence": true,
        "downloadLyricsOnline": true,
        "saveLyricsToLrc": true,
        "downloadArtistInformation": true,
        "gaplessPlayback": true
    }"##;
    let parsed: crate::models::AppSettings =
        serde_json::from_str(legacy_json).expect("legacy settings should parse");
    assert_eq!(
        parsed.bloom_intensity,
        crate::models::BloomIntensity::Intense
    );
    assert_eq!(parsed.replay_gain_mode, crate::models::ReplayGainMode::Off);
    assert_eq!(parsed.onboarding_version, 1);
}
