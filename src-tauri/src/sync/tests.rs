use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use reqwest::header::{AUTHORIZATION, RANGE};
use reqwest::StatusCode;

use crate::db::{Database, Indexer};
use crate::integrations::lyrics::MAX_LRC_BYTES;
use crate::models::{SyncProfile, SyncTrackStats};
use crate::sync::client::{
    apply_synced_playlists, canonicalize_clean, delete_confined_file, parse_pairing_input,
    prune_removed_mirror_tracks, resolve_confined_mirror_path, run_lan_sync_client, sync_temp_path,
};
use crate::sync::manifest::{
    build_sync_manifest, compute_full_sha256, compute_partial_sha256, ManifestServeKind,
    SyncPlaylistEntry,
};
use crate::sync::server::{parse_http_range, start_sync_server_on};
use crate::sync::transcode::{
    ensure_ffmpeg_available_with_bin, transcode_cache_dir, transcode_to_opus_with_bin,
};

static TEST_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEST_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "dafhi-sync-test-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_test_wav(path: &Path, num_samples: u32, payload_seed: u8) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create wav parent");
    }
    let sample_rate: u32 = 44100;
    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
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
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&num_channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&bits_per_sample.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    bytes.resize((44 + data_size) as usize, payload_seed);

    fs::write(path, bytes).expect("write wav");
}

fn open_test_db(root: &Path, name: &str) -> Database {
    let app_data = root.join(format!("{name}-appdata"));
    let playlists = root.join(format!("{name}-playlists"));
    fs::create_dir_all(&app_data).expect("appdata");
    fs::create_dir_all(&playlists).expect("playlists");
    Database::open_at_with_playlists(app_data, playlists).expect("open test db")
}

#[test]
fn partial_sha256_detects_head_tail_and_size_changes() {
    let tmp = TempDirGuard::new("partial-hash");
    let a = tmp.path().join("a.bin");
    let b = tmp.path().join("b.bin");
    let c = tmp.path().join("c.bin");

    // 200 KiB (> 128 KiB so head, middle, and tail regions are distinct)
    let mut data_a = vec![0x11u8; 200 * 1024];
    fs::write(&a, &data_a).unwrap();

    // Mutate only the middle region (outside first 64 KiB and last 64 KiB): partial hash stays identical
    let mut data_mid = data_a.clone();
    data_mid[100 * 1024] = 0x99;
    fs::write(&b, &data_mid).unwrap();

    // Mutate the tail region: partial hash must change
    data_a[199 * 1024] = 0x77;
    fs::write(&c, &data_a).unwrap();

    let hash_a = compute_partial_sha256(&a).unwrap();
    let hash_b = compute_partial_sha256(&b).unwrap();
    let hash_c = compute_partial_sha256(&c).unwrap();

    assert_eq!(hash_a.len(), 64);
    assert_eq!(hash_a, hash_b);
    assert_ne!(hash_a, hash_c);

    // Empty file and small file also hash cleanly
    let empty = tmp.path().join("empty.bin");
    fs::write(&empty, b"").unwrap();
    let small = tmp.path().join("small.bin");
    fs::write(&small, b"hello").unwrap();
    assert_ne!(
        compute_partial_sha256(&empty).unwrap(),
        compute_partial_sha256(&small).unwrap()
    );
}

#[test]
fn manifest_generation_normalizes_playlists_stats_and_opus_paths() {
    let tmp = TempDirGuard::new("manifest");
    let db = open_test_db(tmp.path(), "pc");
    let music = tmp.path().join("Music");
    let track1 = music.join("Artist").join("Album").join("01 Intro.wav");
    let track2 = music.join("Artist").join("Album").join("02 Outro.wav");
    write_test_wav(&track1, 4410, 1);
    write_test_wav(&track2, 4410, 2);

    db.add_folder(&music.to_string_lossy()).unwrap();
    let indexer = Indexer::new();
    indexer.index_all_sync(&db).unwrap();

    let t1 = db
        .get_track_by_path(&track1.to_string_lossy())
        .unwrap()
        .unwrap();
    db.set_track_rating(t1.id, 9).unwrap();
    db.set_track_love(t1.id, 1).unwrap();
    db.record_track_play(t1.id).unwrap();
    db.record_track_skip(t1.id).unwrap();

    // Write custom playlist with #EXTM3U, comments, and #EXTINF
    let custom_dir = db.custom_playlists_dir();
    fs::create_dir_all(&custom_dir).unwrap();
    let m3u = format!(
        "#EXTM3U\n#DAFHI-CREATED:1700000000000\n# Custom comment\n#EXTINF:10,Artist - Intro\n{}\n#EXTINF:20,Missing\nC:\\nonexistent\\ghost.wav\n{}\n",
        track1.display(),
        track2.display()
    );
    fs::write(custom_dir.join("Favorites.m3u8"), m3u).unwrap();

    let (manifest_orig, serve_orig) =
        build_sync_manifest(&db, SyncProfile::Original, None).unwrap();
    assert_eq!(manifest_orig.tracks.len(), 2);
    assert_eq!(
        manifest_orig.tracks[0].rel_path,
        "Artist/Album/01 Intro.wav"
    );
    assert_eq!(
        manifest_orig.tracks[0].serve_rel_path,
        "Artist/Album/01 Intro.wav"
    );
    assert!(serve_orig.contains_key("Artist/Album/01 Intro.wav"));

    assert_eq!(manifest_orig.playlists.len(), 1);
    let pl = &manifest_orig.playlists[0];
    assert_eq!(pl.file_name, "Favorites.m3u8");
    assert!(pl.content.contains("#EXTM3U"));
    assert!(pl.content.contains("#DAFHI-CREATED:1700000000000"));
    assert!(pl.content.contains("# Custom comment"));
    assert!(pl.content.contains("#EXTINF:10,Artist - Intro"));
    assert!(pl.content.contains("Artist/Album/01 Intro.wav"));
    assert!(pl.content.contains("Artist/Album/02 Outro.wav"));
    assert!(!pl.content.contains("ghost.wav"));

    let stats = manifest_orig
        .stats
        .get("Artist/Album/01 Intro.wav")
        .unwrap();
    assert_eq!(stats.rating, 9);
    assert_eq!(stats.love, 1);
    assert_eq!(stats.play_count, 1);
    assert_eq!(stats.skip_count, 1);
    assert!(stats.date_last_played > 0);

    // Compact192 rewrites serve_rel_path & playlist entries to .opus
    let (manifest_opus, _) = build_sync_manifest(&db, SyncProfile::Compact192, None).unwrap();
    assert_eq!(
        manifest_opus.tracks[0].serve_rel_path,
        "Artist/Album/01 Intro.opus"
    );
    assert!(manifest_opus.playlists[0]
        .content
        .contains("Artist/Album/01 Intro.opus"));
}

#[test]
fn manifest_includes_lyrics_sidecars_and_skips_oversized_files() {
    let tmp = TempDirGuard::new("manifest-lyrics");
    let db = open_test_db(tmp.path(), "pc");
    let music = tmp.path().join("Music");
    let track = music.join("Artist").join("01 Song.wav");
    write_test_wav(&track, 4410, 1);
    let lrc = track.with_extension("lrc");
    fs::write(&lrc, "[00:01.00]<00:01.00>Hola <00:01.40>mundo\n").unwrap();

    let oversized = music.join("Artist").join("02 Big.wav");
    write_test_wav(&oversized, 4410, 2);
    fs::write(
        oversized.with_extension("lrc"),
        vec![b'a'; (MAX_LRC_BYTES + 1) as usize],
    )
    .unwrap();

    db.add_folder(&music.to_string_lossy()).unwrap();
    Indexer::new().index_all_sync(&db).unwrap();

    let (manifest, serve) = build_sync_manifest(&db, SyncProfile::Original, None).unwrap();
    assert_eq!(manifest.lyrics.len(), 1, "oversized sidecar is excluded");
    let entry = &manifest.lyrics[0];
    assert_eq!(entry.track_serve_rel_path, "Artist/01 Song.wav");
    assert_eq!(entry.serve_rel_path, "Artist/01 Song.lrc");
    assert_eq!(entry.size, fs::metadata(&lrc).unwrap().len());
    assert_eq!(entry.sha256, compute_full_sha256(&lrc).unwrap());
    let item = serve
        .get("Artist/01 Song.lrc")
        .expect("lyrics in serve map");
    assert_eq!(item.kind, ManifestServeKind::Lyrics);
    assert_eq!(item.mime_type, "text/plain; charset=utf-8");

    let (manifest_opus, _) = build_sync_manifest(&db, SyncProfile::Compact192, None).unwrap();
    assert_eq!(manifest_opus.lyrics.len(), 1);
    assert_eq!(
        manifest_opus.lyrics[0].track_serve_rel_path,
        "Artist/01 Song.opus"
    );
    assert_eq!(manifest_opus.lyrics[0].serve_rel_path, "Artist/01 Song.lrc");
}

#[test]
fn mirror_delete_confinement_and_playlist_rewrite_are_strict() {
    let tmp = TempDirGuard::new("confinement");
    let mirror = tmp.path().join("mirror");
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&mirror).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let mirror_canon = canonicalize_clean(&mirror).unwrap();
    let keep_file = mirror_canon.join("keep.wav");
    let stale_file = mirror_canon.join("sub").join("stale.wav");
    let outside_file = outside.join("precious.wav");
    write_test_wav(&keep_file, 1000, 1);
    write_test_wav(&stale_file, 1000, 2);
    write_test_wav(&outside_file, 1000, 3);

    // Unsafe relative paths rejected
    assert!(resolve_confined_mirror_path(&mirror_canon, "../outside/precious.wav").is_err());
    assert!(resolve_confined_mirror_path(&mirror_canon, "a/../../outside.wav").is_err());
    assert!(resolve_confined_mirror_path(&mirror_canon, "/abs.wav").is_err());
    assert!(resolve_confined_mirror_path(&mirror_canon, "C:drive.wav").is_err());

    // Direct deletion of outside file refused
    let err = delete_confined_file(&mirror_canon, &outside_file).unwrap_err();
    assert!(err.contains("outside mirror root"));
    assert!(outside_file.exists());

    // Prune deletes stale inside mirror, keeps expected and outside untouched
    let mut expected = HashSet::new();
    expected.insert(canonicalize_clean(&keep_file).unwrap());
    let deleted = prune_removed_mirror_tracks(&mirror_canon, &expected).unwrap();
    assert_eq!(deleted, 1);
    assert!(keep_file.exists());
    assert!(!stale_file.exists());
    assert!(outside_file.exists());

    // Playlist rewrite resolves relative entries to local mirror paths & drops traversal entries
    let playlists_dir = tmp.path().join("playlists");
    let entries = vec![SyncPlaylistEntry {
        name: "Roadtrip".to_string(),
        file_name: "../../evil.m3u8".to_string(),
        content: "#EXTM3U\n#EXTINF:5,Track\nkeep.wav\n../outside/precious.wav\n".to_string(),
    }];
    let count = apply_synced_playlists(&entries, &playlists_dir, &mirror_canon).unwrap();
    assert_eq!(count, 1);
    assert!(!tmp.path().join("evil.m3u8").exists());
    let written = fs::read_to_string(playlists_dir.join("evil.m3u8")).unwrap();
    assert!(written.contains("#EXTM3U"));
    assert!(written.contains("#EXTINF:5,Track"));
    assert!(written.contains(&keep_file.to_string_lossy().to_string()));
    assert!(!written.contains("precious.wav"));
}

#[test]
fn apply_sync_stats_snapshot_updates_db_in_one_transaction() {
    let tmp = TempDirGuard::new("stats-tx");
    let db = open_test_db(tmp.path(), "mobile");
    let mirror = tmp.path().join("mirror");
    let track_a = mirror.join("01.wav");
    let track_b = mirror.join("02.wav");
    write_test_wav(&track_a, 4410, 1);
    write_test_wav(&track_b, 4410, 2);

    db.add_folder(&mirror.to_string_lossy()).unwrap();
    Indexer::new().index_all_sync(&db).unwrap();

    let applied = db
        .apply_sync_stats_snapshot(&[
            (
                track_a.to_string_lossy().into_owned(),
                SyncTrackStats {
                    rating: 8,
                    love: 1,
                    play_count: 12,
                    skip_count: 2,
                    date_last_played: 1_700_000_123_000,
                },
            ),
            (
                mirror.join("missing.wav").to_string_lossy().into_owned(),
                SyncTrackStats {
                    rating: 10,
                    love: 1,
                    play_count: 5,
                    skip_count: 0,
                    date_last_played: 100,
                },
            ),
        ])
        .unwrap();

    assert_eq!(applied, 1);
    let reloaded = db
        .get_track_by_path(&track_a.to_string_lossy())
        .unwrap()
        .unwrap();
    assert_eq!(reloaded.rating, 8);
    assert_eq!(reloaded.love, 1);
    assert_eq!(reloaded.play_count, 12);
    assert_eq!(reloaded.skip_count, 2);
    assert_eq!(reloaded.date_last_played, 1_700_000_123_000);
}

#[test]
fn parse_pairing_and_http_range_parsing() {
    assert_eq!(
        parse_pairing_input("ciacco-sync://192.168.1.42:5555?token=secret123", None).unwrap(),
        (
            "http://192.168.1.42:5555".to_string(),
            "secret123".to_string()
        )
    );
    assert_eq!(
        parse_pairing_input("dafhi-sync://192.168.1.42:5555?token=secret123", None).unwrap(),
        (
            "http://192.168.1.42:5555".to_string(),
            "secret123".to_string()
        )
    );
    assert_eq!(
        parse_pairing_input("10.0.0.5:8080", Some("override")).unwrap(),
        ("http://10.0.0.5:8080".to_string(), "override".to_string())
    );
    assert_eq!(
        parse_pairing_input("http://127.0.0.1:9000/?token=tok", Some("explicit")).unwrap(),
        ("http://127.0.0.1:9000".to_string(), "explicit".to_string())
    );
    assert!(parse_pairing_input("http://127.0.0.1:9000", None).is_err());

    // v4 pins the wire protocol: older pairings and unknown versions are rejected.
    assert_eq!(
        parse_pairing_input("ciacco-sync://192.168.1.42:5555?v=4&token=tok", None).unwrap(),
        ("http://192.168.1.42:5555".to_string(), "tok".to_string())
    );
    assert!(parse_pairing_input("ciacco-sync://192.168.1.42:5555?v=3&token=tok", None).is_err());
    assert!(parse_pairing_input("ciacco-sync://192.168.1.42:5555?v=abc&token=tok", None).is_err());

    assert_eq!(parse_http_range("bytes=0-9", 100), Some((0, 9)));
    assert_eq!(parse_http_range("bytes=50-", 100), Some((50, 99)));
    assert_eq!(parse_http_range("bytes=-20", 100), Some((80, 99)));
    assert_eq!(parse_http_range("bytes=100-", 100), None);
    assert_eq!(parse_http_range("bytes=5-2", 100), None);
}

#[tokio::test]
async fn transcode_missing_ffmpeg_returns_clear_error() {
    let tmp = TempDirGuard::new("missing-ffmpeg");
    let err = ensure_ffmpeg_available_with_bin("dafhi-nonexistent-ffmpeg-binary-xyz")
        .await
        .unwrap_err();
    assert!(err.contains("ffmpeg is required for Compact Opus mode"));

    let src = tmp.path().join("src.wav");
    write_test_wav(&src, 4410, 1);
    let cache = transcode_cache_dir(tmp.path());
    let err2 = transcode_to_opus_with_bin(
        "dafhi-nonexistent-ffmpeg-binary-xyz",
        &src,
        "abcd1234",
        SyncProfile::Compact192,
        &cache,
    )
    .await
    .unwrap_err();
    assert!(err2.contains("ffmpeg is required for Compact Opus mode"));
}

#[tokio::test]
async fn localhost_e2e_sync_range_resume_cancellation_and_incremental_prune() {
    let tmp = TempDirGuard::new("e2e");

    // --- Setup PC server library ---
    let pc_db = open_test_db(tmp.path(), "pc");
    let pc_music = tmp.path().join("pc_music");
    let track1 = pc_music.join("Artist").join("01 First.wav");
    let track2 = pc_music.join("Artist").join("02 Second.wav");
    // ~176 KiB each so partial SHA-256 and HTTP Range resume are meaningfully exercised
    write_test_wav(&track1, 88200, 0x2A);
    write_test_wav(&track2, 88200, 0x3B);

    pc_db.add_folder(&pc_music.to_string_lossy()).unwrap();
    Indexer::new().index_all(&pc_db).await.unwrap();

    let t1 = pc_db
        .get_track_by_path(&track1.to_string_lossy())
        .unwrap()
        .unwrap();
    pc_db.set_track_rating(t1.id, 10).unwrap();
    pc_db.record_track_play(t1.id).unwrap();

    let pc_custom_pl = pc_db.custom_playlists_dir();
    fs::create_dir_all(&pc_custom_pl).unwrap();
    fs::write(
        pc_custom_pl.join("Workout.m3u8"),
        format!("#EXTM3U\n#EXTINF:2,First\n{}\n", track1.display()),
    )
    .unwrap();

    // UTF-16 LE sidecar: bytes must travel verbatim (the phone reader honors the BOM).
    let mut lrc_bytes = vec![0xFF, 0xFE];
    for unit in "[00:01.00]<00:01.00>Hola <00:01.40>mundo\r\n".encode_utf16() {
        lrc_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(track1.with_extension("lrc"), &lrc_bytes).unwrap();

    let server = start_sync_server_on(&pc_db, SyncProfile::Original, "127.0.0.1:0")
        .await
        .expect("start localhost sync server");
    let token = server.info().token.clone().unwrap();
    let addr = server.local_addr();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let pairing_url = format!("ciacco-sync://127.0.0.1:{}?v=4&token={token}", addr.port());
    assert!(server
        .info()
        .url
        .as_deref()
        .is_some_and(|u| u.starts_with("ciacco-sync://")));

    assert!(server.info().qr_svg.as_deref().unwrap().starts_with("<svg"));
    assert_eq!(server.info().track_count, 2);

    // Verify auth, protocol version & path traversal rejection directly via HTTP
    let http = reqwest::Client::new();
    let unauth = http
        .get(format!("{base_url}/manifest"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let outdated = http
        .get(format!("{base_url}/manifest"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(outdated.status(), StatusCode::UPGRADE_REQUIRED);

    let mut sync_headers = reqwest::header::HeaderMap::new();
    sync_headers.insert(
        reqwest::header::HeaderName::from_static("x-ciacco-sync-version"),
        reqwest::header::HeaderValue::from_static("4"),
    );
    let http = reqwest::Client::builder()
        .default_headers(sync_headers)
        .build()
        .unwrap();

    let traversal = http
        .get(format!("{base_url}/file?rel=../secret.txt"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(traversal.status(), StatusCode::FORBIDDEN);

    let range_resp = http
        .get(format!("{base_url}/file?rel=Artist/01%20First.wav"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(RANGE, "bytes=0-1023")
        .send()
        .await
        .unwrap();
    assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range_resp
            .headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );
    let partial_bytes = range_resp.bytes().await.unwrap();
    assert_eq!(partial_bytes.len(), 1024);

    // Ecosystem presence: a paired device can read live playback as JSON.
    let now_playing = http
        .get(format!("{base_url}/now-playing"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(now_playing.status(), StatusCode::OK);
    let np: crate::models::SyncNowPlaying =
        serde_json::from_slice(&now_playing.bytes().await.unwrap()).unwrap();
    assert!(!np.device.is_empty());
    assert!(np.title.is_none());

    // --- Test 1: Pre-seed a partial `.sync.tmp` for track1 and verify HTTP Range resume ---
    let mobile_db = open_test_db(tmp.path(), "mobile");
    let mobile_mirror = tmp.path().join("mobile_mirror");
    let track1_hash = compute_partial_sha256(&track1).unwrap();
    let mobile_track1_dest = mobile_mirror.join("Artist").join("01 First.wav");
    let mobile_track1_tmp =
        sync_temp_path(&mobile_track1_dest, SyncProfile::Original, &track1_hash);
    fs::create_dir_all(mobile_track1_tmp.parent().unwrap()).unwrap();
    let original_t1_bytes = fs::read(&track1).unwrap();
    fs::write(&mobile_track1_tmp, &original_t1_bytes[..4096]).unwrap();

    // Also pre-seed a stale-hash temp file to confirm it is ignored and cleaned up.
    let stale_tmp = sync_temp_path(&mobile_track1_dest, SyncProfile::Original, "stale0000000");
    fs::write(&stale_tmp, b"corrupt-stale-bytes").unwrap();

    // --- Test 2: Cancellation before starting stops cleanly without copying ---
    let cancel_now = Arc::new(AtomicBool::new(true));
    let cancelled = run_lan_sync_client(
        mobile_db.clone(),
        &Indexer::new(),
        None,
        pairing_url.clone(),
        None,
        Some(mobile_mirror.to_string_lossy().into_owned()),
        cancel_now,
    )
    .await;
    assert!(cancelled.is_err());
    assert!(mobile_track1_tmp.exists());

    // --- Test 3: Full sync resumes from 4096-byte `.sync.tmp`, indexes, writes playlists & stats ---
    let cancel_false = Arc::new(AtomicBool::new(false));
    let res1 = run_lan_sync_client(
        mobile_db.clone(),
        &Indexer::new(),
        None,
        pairing_url.clone(),
        None,
        Some(mobile_mirror.to_string_lossy().into_owned()),
        Arc::clone(&cancel_false),
    )
    .await
    .expect("first sync should succeed");

    assert_eq!(res1.copied, 2);
    assert_eq!(res1.skipped, 0);
    assert_eq!(res1.deleted, 0);
    assert_eq!(res1.playlists_applied, 1);
    assert_eq!(res1.stats_applied, 1);

    let mobile_track1 = mobile_mirror.join("Artist").join("01 First.wav");
    let mobile_track2 = mobile_mirror.join("Artist").join("02 Second.wav");
    assert_eq!(fs::read(&mobile_track1).unwrap(), original_t1_bytes);
    assert!(!mobile_track1_tmp.exists());
    assert!(!stale_tmp.exists());
    assert!(mobile_track2.exists());

    // Lyrics sidecar mirrored byte-for-byte next to its audio.
    let mobile_lrc = mobile_mirror.join("Artist").join("01 First.lrc");
    assert_eq!(fs::read(&mobile_lrc).unwrap(), lrc_bytes);

    // Playlist rewritten to point to local mirror path
    let mobile_playlists = mobile_db.get_custom_playlists().unwrap();
    assert_eq!(mobile_playlists.len(), 1);
    assert_eq!(
        mobile_playlists[0].track_paths,
        vec![mobile_track1.to_string_lossy().into_owned()]
    );

    // Stats applied on mobile DB
    let mobile_t1 = mobile_db
        .get_track_by_path(&mobile_track1.to_string_lossy())
        .unwrap()
        .unwrap();
    assert_eq!(mobile_t1.rating, 10);
    assert_eq!(mobile_t1.play_count, 1);

    // --- Test 4: Second sync skips unchanged tracks ---
    let res2 = run_lan_sync_client(
        mobile_db.clone(),
        &Indexer::new(),
        None,
        pairing_url.clone(),
        None,
        Some(mobile_mirror.to_string_lossy().into_owned()),
        Arc::clone(&cancel_false),
    )
    .await
    .expect("second sync should succeed");
    assert_eq!(res2.copied, 0);
    assert_eq!(res2.skipped, 2);
    assert_eq!(res2.deleted, 0);
    assert_eq!(fs::read(&mobile_lrc).unwrap(), lrc_bytes);

    server.stop().await;

    // --- Test 5: Removing track2 on PC causes deletion on mobile mirror ---
    fs::remove_file(&track2).unwrap();
    let server2 = start_sync_server_on(&pc_db, SyncProfile::Original, "127.0.0.1:0")
        .await
        .unwrap();
    let pairing2 = format!(
        "ciacco-sync://127.0.0.1:{}?token={}",
        server2.local_addr().port(),
        server2.info().token.as_ref().unwrap()
    );
    let res3 = run_lan_sync_client(
        mobile_db.clone(),
        &Indexer::new(),
        None,
        pairing2,
        None,
        Some(mobile_mirror.to_string_lossy().into_owned()),
        cancel_false,
    )
    .await
    .unwrap();
    assert_eq!(res3.copied, 0);
    assert_eq!(res3.skipped, 1);
    assert_eq!(res3.deleted, 1);
    assert!(!mobile_track2.exists());
    assert!(mobile_track1.exists());
    assert_eq!(fs::read(&mobile_lrc).unwrap(), lrc_bytes);

    server2.stop().await;
}

#[test]
fn sync_temp_path_varies_by_profile_and_source_hash() {
    let dest = Path::new("/mirror/Artist/Track.opus");
    let p1 = sync_temp_path(dest, SyncProfile::Original, "abcdef1234567890");
    let p2 = sync_temp_path(dest, SyncProfile::Compact192, "abcdef1234567890");
    let p3 = sync_temp_path(dest, SyncProfile::Compact256, "abcdef1234567890");
    let p4 = sync_temp_path(dest, SyncProfile::Compact192, "fedcba9876543210");
    assert_ne!(p1, p2);
    assert_ne!(p2, p3);
    assert_ne!(p2, p4);
}

#[tokio::test]
async fn sync_reenables_hidden_mirror_folder_and_saves_index_on_mid_sync_cancel() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let tmp = TempDirGuard::new("cancel-index");
    let pc_db = open_test_db(tmp.path(), "pc");
    let pc_music = tmp.path().join("pc_music");
    let t1 = pc_music.join("01.wav");
    let t2 = pc_music.join("02.wav");
    write_test_wav(&t1, 4410, 0x11);
    write_test_wav(&t2, 4410, 0x22);
    pc_db.add_folder(&pc_music.to_string_lossy()).unwrap();
    Indexer::new().index_all(&pc_db).await.unwrap();

    // Serve a Compact192-shaped manifest (served_size = None) where file 2 cancels sync mid-stream.
    let mut manifest = build_sync_manifest(&pc_db, SyncProfile::Compact192, None)
        .unwrap()
        .0;
    manifest
        .tracks
        .sort_by(|a, b| a.serve_rel_path.cmp(&b.serve_rel_path));
    let manifest_json = serde_json::to_vec(&manifest).unwrap();
    let t1_bytes = fs::read(&t1).unwrap();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_on_second = Arc::clone(&cancel_flag);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_task = tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            if first_line.starts_with("POST /sync-request ") {
                let ack = br#"{"ready":true}"#;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    ack.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(ack).await;
            } else if first_line.starts_with("GET /manifest ") {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    manifest_json.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&manifest_json).await;
            } else if first_line.contains("01.opus") {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    t1_bytes.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&t1_bytes).await;
            } else {
                cancel_on_second.store(true, Ordering::SeqCst);
                let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(b"partial").await;
            }
        }
    });

    let mobile_db = open_test_db(tmp.path(), "mobile");
    let mirror = tmp.path().join("mirror");
    fs::create_dir_all(&mirror).unwrap();
    let mirror_canon = canonicalize_clean(&mirror).unwrap();

    let res = run_lan_sync_client(
        mobile_db.clone(),
        &Indexer::new(),
        None,
        format!("http://127.0.0.1:{port}?token=tok"),
        None,
        Some(mirror_canon.to_string_lossy().into_owned()),
        cancel_flag,
    )
    .await;
    assert!(res.is_err());
    server_task.abort();

    // Completed first track's index entry must have been persisted on cancel.
    let index_json = fs::read_to_string(mirror_canon.join(".ciacco-sync-index.json")).unwrap();
    assert!(index_json.contains("01.opus"));
    assert!(!index_json.contains("02.opus"));

    // Verify hidden mirror folder is re-enabled by add_folder / sync.
    let folder = mobile_db
        .add_folder(&mirror_canon.to_string_lossy())
        .unwrap();
    assert!(folder.show_in_collection);
}
