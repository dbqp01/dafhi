//! Artist Info integration: Deezer profile & related artists + TheAudioDB portrait
//! and biography + Wikipedia REST summary, with a persistent JSON disk cache
//! (monthly refresh by default, max 1000 entries) and permanent local copies of
//! artist photos under `Cache/artist-images/`.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageFormat};
use serde::{Deserialize, Serialize};

use crate::integrations::{
    encode_url_segment, json_body, IntegrationsResult, ARTIST_INFO_CACHE_TTL_DAYS,
};
use crate::models::{ArtistInfo, SimilarArtist};

const MAX_CACHE_ENTRIES: usize = 1000;
const CACHE_TTL_SECS: u64 = ARTIST_INFO_CACHE_TTL_DAYS * 24 * 60 * 60;
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);
/// Artist portraits are small; anything bigger is not a portrait.
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Portraits are painted at ~100-300 px; 512 keeps HiDPI crisp without the
/// WebView decoding a 1000x1000 source (~4 MB RGBA) per artist on screen.
const PORTRAIT_MAX_DIM: u32 = 512;
const PORTRAIT_JPEG_QUALITY: u8 = 85;
const IMAGE_DIR_NAME: &str = "artist-images";
const PORTRAIT_SWEEP_MARKER: &str = ".portraits-512";
/// TheAudioDB's documented public test key; if revoked, the chain falls through.
const AUDIODB_KEY: &str = "123";
const USER_AGENT: &str = concat!(
    "Ciacco/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/dbqp01)"
);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedArtistEntry {
    info: ArtistInfo,
    fetched_at_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct ArtistCacheFile {
    entries: HashMap<String, CachedArtistEntry>,
}

struct ArtistCacheInner {
    path: PathBuf,
    image_dir: PathBuf,
    max_entries: usize,
    ttl_secs: u64,
    state: Mutex<Option<ArtistCacheFile>>,
}

/// Persistent JSON cache for artist info (`<appData>/Ciacco/Cache/artist-info-cache.json`).
#[derive(Clone)]
pub struct ArtistInfoCache {
    inner: Arc<ArtistCacheInner>,
}

impl ArtistInfoCache {
    pub fn in_app_data_dir(app_data_dir: &Path) -> Self {
        let path = app_data_dir.join("Cache").join("artist-info-cache.json");
        Self::with_config(path, MAX_CACHE_ENTRIES, CACHE_TTL_SECS)
    }

    pub fn with_config(path: PathBuf, max_entries: usize, ttl_secs: u64) -> Self {
        let image_dir = path
            .parent()
            .map(|dir| dir.join(IMAGE_DIR_NAME))
            .unwrap_or_else(|| PathBuf::from(IMAGE_DIR_NAME));
        Self {
            inner: Arc::new(ArtistCacheInner {
                path,
                image_dir,
                max_entries,
                ttl_secs,
                state: Mutex::new(None),
            }),
        }
    }

    pub fn image_dir(&self) -> &Path {
        &self.inner.image_dir
    }

    /// One-time startup pass over portraits cached by older builds at full
    /// resolution; runs off-thread and leaves a marker once it has finished.
    pub fn spawn_portrait_sweep(&self) {
        let image_dir = self.inner.image_dir.clone();
        let spawned = std::thread::Builder::new()
            .name("portrait-shrink".into())
            .spawn(move || {
                let marker = image_dir.join(PORTRAIT_SWEEP_MARKER);
                if marker.exists() || !image_dir.is_dir() {
                    return;
                }
                let mut all_ok = true;
                if let Ok(entries) = std::fs::read_dir(&image_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                            continue;
                        };
                        if !matches!(ext, "jpg" | "jpeg" | "png") {
                            continue;
                        }
                        let Ok(bytes) = std::fs::read(&path) else {
                            all_ok = false;
                            continue;
                        };
                        let Some(smaller) = shrink_portrait(&bytes, ext) else {
                            continue;
                        };
                        let tmp_path = path.with_extension("tmp");
                        if std::fs::write(&tmp_path, &smaller).is_err() {
                            all_ok = false;
                            continue;
                        }
                        if path.exists() {
                            let _ = std::fs::remove_file(&path);
                        }
                        if std::fs::rename(&tmp_path, &path).is_err() {
                            let _ = std::fs::remove_file(&tmp_path);
                            all_ok = false;
                        }
                    }
                }
                if all_ok {
                    let _ = std::fs::write(&marker, b"1");
                }
            });
        if let Err(error) = spawned {
            log::warn!("[ArtistInfo] Could not start portrait shrink sweep: {error}");
        }
    }

    fn normalize_key(artist_name: &str) -> String {
        artist_name.trim().to_lowercase()
    }

    fn load_from_disk(path: &Path) -> ArtistCacheFile {
        if !path.is_file() {
            return ArtistCacheFile::default();
        }
        match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => ArtistCacheFile::default(),
        }
    }

    fn save_to_disk(path: &Path, data: &ArtistCacheFile) {
        let Some(parent) = path.parent() else {
            return;
        };
        if let Err(error) = std::fs::create_dir_all(parent) {
            log::warn!("[ArtistInfo] Failed to create cache directory: {error}");
            return;
        }
        let Ok(json) = serde_json::to_string_pretty(data) else {
            return;
        };
        // Write a sibling temp file and rename it into place so a crash mid-write
        // cannot leave a truncated cache that resets to default on next launch.
        let tmp_path = path.with_extension("json.tmp");
        if let Err(error) = std::fs::write(&tmp_path, json) {
            log::warn!("[ArtistInfo] Failed to write artist cache: {error}");
            return;
        }
        // Windows rename does not replace an existing file, and antivirus or the
        // indexer can briefly hold either path: retry instead of losing the save.
        for attempt in 0..5 {
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
            match std::fs::rename(&tmp_path, path) {
                Ok(()) => return,
                Err(error) if attempt == 4 => {
                    log::warn!("[ArtistInfo] Failed to replace artist cache: {error}");
                    let _ = std::fs::remove_file(&tmp_path);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    pub fn get(&self, artist_name: &str, now_secs: u64) -> Option<ArtistInfo> {
        self.get_with_ttl(artist_name, now_secs, self.inner.ttl_secs)
    }

    /// Returns stale entries as misses but keeps them on disk: a later refresh
    /// replaces the metadata and its photo, and untouched artists keep their image.
    pub fn get_with_ttl(
        &self,
        artist_name: &str,
        now_secs: u64,
        ttl_secs: u64,
    ) -> Option<ArtistInfo> {
        let key = Self::normalize_key(artist_name);
        if key.is_empty() {
            return None;
        }

        let mut guard = self.inner.state.lock().ok()?;
        if guard.is_none() {
            *guard = Some(Self::load_from_disk(&self.inner.path));
        }

        let cache = guard.as_mut()?;
        cache.entries.get(&key).and_then(|entry| {
            (now_secs.saturating_sub(entry.fetched_at_secs) < ttl_secs).then(|| entry.info.clone())
        })
    }

    pub fn insert(&self, artist_name: &str, info: ArtistInfo, now_secs: u64) {
        let key = Self::normalize_key(artist_name);
        if key.is_empty() {
            return;
        }

        let Ok(mut guard) = self.inner.state.lock() else {
            return;
        };
        if guard.is_none() {
            *guard = Some(Self::load_from_disk(&self.inner.path));
        }
        let Some(cache) = guard.as_mut() else {
            return;
        };

        // The replaced entry's photo is superseded by the new one.
        if let Some(old) = cache.entries.get(&key) {
            if !old.info.image_path.is_empty() && old.info.image_path != info.image_path {
                remove_cached_image(&self.inner.image_dir, &old.info.image_path);
            }
        }

        // Enforce max_entries by evicting the oldest entries (and their photos).
        while cache.entries.len() >= self.inner.max_entries && !cache.entries.contains_key(&key) {
            let oldest = cache
                .entries
                .iter()
                .min_by_key(|(_, v)| v.fetched_at_secs)
                .map(|(k, _)| k.clone());
            let Some(oldest_key) = oldest else {
                break;
            };
            if let Some(evicted) = cache.entries.remove(&oldest_key) {
                remove_cached_image(&self.inner.image_dir, &evicted.info.image_path);
            }
        }

        cache.entries.insert(
            key,
            CachedArtistEntry {
                info,
                fetched_at_secs: now_secs,
            },
        );
        Self::save_to_disk(&self.inner.path, cache);
    }
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn image_ext(image_url: &str) -> &'static str {
    match image_url
        .split(['?', '#'])
        .next()
        .and_then(|path| path.rsplit('.').next())
    {
        Some("jpeg") => "jpeg",
        Some("png") => "png",
        Some("webp") => "webp",
        _ => "jpg",
    }
}

/// Stable file name for a portrait URL, so the same URL maps to the same file
/// on every refresh and the image is only downloaded when it actually changes.
fn image_file_name(image_url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a 64
    for byte in image_url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}.{}", image_ext(image_url))
}

/// Downscales a portrait in its own format. Returns `None` when the image is
/// already small enough or cannot be decoded (then the original bytes are kept).
/// shortcut: webp portraits are left untouched, TheAudioDB/Deezer serve JPEG.
fn shrink_portrait(bytes: &[u8], ext: &str) -> Option<Vec<u8>> {
    if !matches!(ext, "jpg" | "jpeg" | "png") {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?;
    if decoded.width() <= PORTRAIT_MAX_DIM && decoded.height() <= PORTRAIT_MAX_DIM {
        return None;
    }
    let resized = decoded.resize(PORTRAIT_MAX_DIM, PORTRAIT_MAX_DIM, FilterType::Triangle);
    let mut out = Vec::new();
    if ext == "png" {
        resized
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .ok()?;
    } else {
        let rgb = resized.to_rgb8();
        let mut encoder = JpegEncoder::new_with_quality(&mut out, PORTRAIT_JPEG_QUALITY);
        encoder
            .encode(&rgb, rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
            .ok()?;
    }
    Some(out)
}

fn remove_cached_image(image_dir: &Path, path: &str) {
    if path.is_empty() {
        return;
    }
    let file = Path::new(path);
    if file.starts_with(image_dir) {
        let _ = std::fs::remove_file(file);
    }
}

/// Downloads the portrait once into the app cache and returns its local path.
async fn cache_artist_image(http: &reqwest::Client, image_dir: &Path, image_url: &str) -> String {
    let path = image_dir.join(image_file_name(image_url));
    if path.is_file() {
        return path.to_string_lossy().into_owned();
    }

    let Ok(resp) = http
        .get(image_url)
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .send()
        .await
    else {
        return String::new();
    };
    if !resp.status().is_success() {
        return String::new();
    }
    let bytes = match resp.bytes().await {
        Ok(bytes) => bytes,
        Err(_) => return String::new(),
    };
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return String::new();
    }
    if std::fs::create_dir_all(image_dir).is_err() {
        return String::new();
    }
    let shrunk = shrink_portrait(&bytes, image_ext(image_url));
    let payload: &[u8] = shrunk.as_deref().unwrap_or(bytes.as_ref());
    let tmp_path = path.with_extension("tmp");
    if std::fs::write(&tmp_path, payload).is_err() {
        return String::new();
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    if std::fs::rename(&tmp_path, &path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return String::new();
    }
    path.to_string_lossy().into_owned()
}

/// Fetch artist info from the local cache (monthly default, `refresh_days`
/// overrides; 0 forces a refetch), or in parallel from Deezer + Wikipedia on a
/// miss. The portrait is stored locally once and reused across refreshes while
/// the remote URL stays the same.
pub async fn get_artist_info(
    http: &reqwest::Client,
    cache: &ArtistInfoCache,
    artist_name: &str,
    refresh_days: Option<u32>,
) -> IntegrationsResult<ArtistInfo> {
    let trimmed = artist_name.trim();
    if trimmed.is_empty() {
        return Ok(ArtistInfo::default());
    }

    let ttl_secs = match refresh_days {
        Some(days) => u64::from(days) * 24 * 60 * 60,
        None => CACHE_TTL_SECS,
    };
    let now = current_unix_secs();
    let cache_for_get = cache.clone();
    let name_for_get = trimmed.to_string();
    let cached_opt = tokio::task::spawn_blocking(move || {
        cache_for_get.get_with_ttl(&name_for_get, now, ttl_secs)
    })
    .await
    .ok()
    .flatten()
    // A cached generic Deezer avatar means the name was never really resolved;
    // refetch so the fallback chain can find a real portrait.
    .filter(|info| !is_deezer_placeholder(&info.image_url));
    if let Some(mut cached) = cached_opt {
        // Always guarantee the real artist name is preserved.
        if cached.name.trim().is_empty() || cached.name.eq_ignore_ascii_case("unknown artist") {
            cached.name = trimmed.to_string();
        }
        if !cached.image_url.is_empty() {
            cached.image_path =
                cache_artist_image(http, cache.image_dir(), &cached.image_url).await;
        }
        return Ok(cached);
    }

    let (deezer_opt, audiodb_opt, wiki_opt) = tokio::join!(
        fetch_deezer_artist(http, trimmed),
        fetch_theaudiodb_artist(http, trimmed),
        fetch_wikipedia_for_lang(http, trimmed, "en")
    );

    let mut info = ArtistInfo {
        name: trimmed.to_string(),
        biography: String::new(),
        url: String::new(),
        image_url: String::new(),
        image_path: String::new(),
        similar_artists: Vec::new(),
    };

    if let Some(dz) = deezer_opt {
        if !dz.image_url.is_empty() {
            info.image_url = dz.image_url;
        }
        if !dz.url.is_empty() {
            info.url = dz.url;
        }
        info.similar_artists = dz.similar_artists;
    }

    // Portrait fallback chain: Deezer → TheAudioDB → Wikipedia.
    if info.image_url.is_empty() {
        if let Some(adb) = &audiodb_opt {
            if !adb.image_url.is_empty() {
                info.image_url = adb.image_url.clone();
            }
        }
    }

    if let Some(wiki) = wiki_opt {
        if !wiki.biography.is_empty() {
            info.biography = wiki.biography;
        }
        if !wiki.url.is_empty() {
            info.url = wiki.url;
        }
        if info.image_url.is_empty() && !wiki.image_url.is_empty() {
            info.image_url = wiki.image_url;
        }
    }

    // Wikipedia's extract wins; TheAudioDB's editorial bio fills the gaps.
    if info.biography.is_empty() {
        if let Some(adb) = audiodb_opt {
            info.biography = adb.biography;
        }
    }

    if !info.image_url.is_empty() {
        info.image_path = cache_artist_image(http, cache.image_dir(), &info.image_url).await;
    }

    // Only cache when we actually fetched at least one piece of metadata.
    let has_data = !info.biography.is_empty()
        || !info.image_url.is_empty()
        || !info.url.is_empty()
        || !info.similar_artists.is_empty();
    if has_data {
        let cache_for_insert = cache.clone();
        let name_for_insert = trimmed.to_string();
        let info_for_insert = info.clone();
        let _ = tokio::task::spawn_blocking(move || {
            cache_for_insert.insert(&name_for_insert, info_for_insert, now);
        })
        .await;
    }

    Ok(info)
}

// --- Deezer API ---

struct DeezerArtistData {
    url: String,
    image_url: String,
    similar_artists: Vec<SimilarArtist>,
}

#[derive(Debug, Deserialize)]
struct DeezerArtistSearchResponse {
    #[serde(default)]
    data: Vec<DeezerArtistItem>,
}

#[derive(Debug, Deserialize)]
struct DeezerArtistItem {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    picture_xl: String,
    #[serde(default)]
    picture_big: String,
    #[serde(default)]
    picture_medium: String,
    #[serde(default)]
    picture: String,
}

impl DeezerArtistItem {
    fn best_image(&self) -> String {
        // 500px covers every portrait slot at up to 2x DPI; the 1000px rendition
        // only balloons the permanent image cache.
        for candidate in [
            &self.picture_big,
            &self.picture_xl,
            &self.picture_medium,
            &self.picture,
        ] {
            if !candidate.trim().is_empty() && !is_deezer_placeholder(candidate) {
                return candidate.clone();
            }
        }
        String::new()
    }
}

/// Deezer serves `.../images/artist//1000x1000-...jpg` (empty hash) as its
/// generic "no photo" avatar. It downloads fine, so a size or status check
/// cannot tell it apart from a real portrait.
fn is_deezer_placeholder(url: &str) -> bool {
    url.contains("/artist//")
}

async fn fetch_deezer_artist(
    http: &reqwest::Client,
    artist_name: &str,
) -> Option<DeezerArtistData> {
    let resp = http
        .get("https://api.deezer.com/search/artist")
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .query(&[("q", artist_name), ("limit", "5")])
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let search: DeezerArtistSearchResponse = json_body(resp).await?;
    let target_lower = artist_name.to_lowercase();
    let artist = search
        .data
        .iter()
        .find(|a| a.name.to_lowercase() == target_lower)
        .or_else(|| search.data.first())?;

    let artist_id = artist.id;
    let url = artist.link.clone();
    let image_url = artist.best_image();

    // Fetch up to 6 related/similar artists.
    let related_url = format!("https://api.deezer.com/artist/{}/related", artist_id);
    let similar_artists = match http
        .get(&related_url)
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .query(&[("limit", "6")])
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => {
            match json_body::<DeezerArtistSearchResponse>(r).await {
                Some(rel) => rel
                    .data
                    .into_iter()
                    .take(6)
                    .filter(|a| !a.name.trim().is_empty())
                    .map(|a| SimilarArtist {
                        image_url: a.best_image(),
                        name: a.name,
                        url: a.link,
                    })
                    .collect(),
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    Some(DeezerArtistData {
        url,
        image_url,
        similar_artists,
    })
}

// --- TheAudioDB (free community music database) ---

struct AudioDbArtistData {
    biography: String,
    image_url: String,
}

#[derive(Debug, Deserialize)]
struct AudioDbSearchResponse {
    #[serde(default)]
    artists: Option<Vec<AudioDbArtistItem>>,
}

#[derive(Debug, Deserialize)]
struct AudioDbArtistItem {
    #[serde(default, rename = "strArtist")]
    name: String,
    #[serde(default, rename = "strArtistThumb")]
    thumb: String,
    #[serde(default, rename = "strArtistCutout")]
    cutout: String,
    #[serde(default, rename = "strBiography")]
    biography: String,
}

impl AudioDbArtistItem {
    fn best_image(&self) -> String {
        // Square press shot first; the cutout is a transparent hero image.
        for candidate in [&self.thumb, &self.cutout] {
            if !candidate.trim().is_empty() {
                return candidate.clone();
            }
        }
        String::new()
    }
}

async fn fetch_theaudiodb_artist(
    http: &reqwest::Client,
    artist_name: &str,
) -> Option<AudioDbArtistData> {
    let resp = http
        .get(format!(
            "https://www.theaudiodb.com/api/v1/json/{AUDIODB_KEY}/search.php"
        ))
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .query(&[("s", artist_name)])
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let search: AudioDbSearchResponse = json_body(resp).await?;
    let target_lower = artist_name.to_lowercase();
    let artist = search
        .artists?
        .into_iter()
        .find(|a| a.name.to_lowercase() == target_lower)?;

    Some(AudioDbArtistData {
        biography: artist.biography.trim().to_string(),
        image_url: artist.best_image(),
    })
}

// --- Wikipedia REST + MediaWiki fallback ---

struct WikiArtistData {
    biography: String,
    url: String,
    image_url: String,
}

#[derive(Debug, Deserialize)]
struct WikiSummaryResponse {
    #[serde(rename = "type", default)]
    page_type: String,
    #[serde(default)]
    extract: String,
    #[serde(default)]
    thumbnail: Option<WikiThumbnail>,
    #[serde(default)]
    content_urls: Option<WikiContentUrls>,
}

#[derive(Debug, Deserialize)]
struct WikiThumbnail {
    #[serde(default)]
    source: String,
}

#[derive(Debug, Deserialize)]
struct WikiContentUrls {
    #[serde(default)]
    desktop: Option<WikiDesktopUrl>,
}

#[derive(Debug, Deserialize)]
struct WikiDesktopUrl {
    #[serde(default)]
    page: String,
}

#[derive(Debug, Deserialize)]
struct MediaWikiSearchResponse {
    #[serde(default)]
    query: Option<MediaWikiQuery>,
}

#[derive(Debug, Deserialize)]
struct MediaWikiQuery {
    #[serde(default)]
    search: Vec<MediaWikiSearchHit>,
}

#[derive(Debug, Deserialize)]
struct MediaWikiSearchHit {
    #[serde(default)]
    title: String,
}

async fn fetch_wikipedia_for_lang(
    http: &reqwest::Client,
    artist_name: &str,
    lang: &str,
) -> Option<WikiArtistData> {
    // Only the music-focused search is trusted: a direct summary of a common band
    // name can resolve to an unrelated article (Queen, Placebo, Bush...).
    let search_url = format!("https://{}.wikipedia.org/w/api.php", lang);
    let query = format!("{} musician OR band OR singer", artist_name);
    let resp = http
        .get(&search_url)
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .query(&[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", query.as_str()),
            ("srlimit", "3"),
            ("format", "json"),
        ])
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let search_data: MediaWikiSearchResponse = json_body(resp).await?;
    let hits = search_data.query?.search;
    for hit in hits {
        if hit.title.trim().is_empty() {
            continue;
        }
        if let Some(summary) = fetch_wiki_rest_page(http, lang, &hit.title).await {
            if summary.page_type != "disambiguation" && !summary.extract.trim().is_empty() {
                return Some(summary_to_wiki_data(summary));
            }
        }
    }

    None
}

async fn fetch_wiki_rest_page(
    http: &reqwest::Client,
    lang: &str,
    title: &str,
) -> Option<WikiSummaryResponse> {
    let encoded = encode_wiki_path_segment(title);
    let url = format!(
        "https://{}.wikipedia.org/api/rest_v1/page/summary/{}",
        lang, encoded
    );

    let resp = http
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .timeout(HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    json_body(resp).await
}

fn summary_to_wiki_data(summary: WikiSummaryResponse) -> WikiArtistData {
    let url = summary
        .content_urls
        .and_then(|c| c.desktop)
        .map(|d| d.page)
        .unwrap_or_default();
    let image_url = summary.thumbnail.map(|t| t.source).unwrap_or_default();
    WikiArtistData {
        biography: summary.extract.trim().to_string(),
        url,
        image_url,
    }
}

/// Percent-encode a Wikipedia page title for `/page/summary/{title}`.
fn encode_wiki_path_segment(input: &str) -> String {
    let replaced = input.trim().replace(' ', "_");
    encode_url_segment(&replaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_cache_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dafhi_artist_cache_{}_{}.json",
            name,
            std::process::id()
        ))
    }

    #[test]
    fn artist_cache_read_write_and_ttl_eviction() {
        let path = temp_cache_path("ttl");
        let _ = std::fs::remove_file(&path);

        let ttl = 14 * 24 * 60 * 60;
        let cache = ArtistInfoCache::with_config(path.clone(), 150, ttl);

        let info = ArtistInfo {
            name: "Daft Punk".to_string(),
            biography: "French electronic music duo.".to_string(),
            url: "https://en.wikipedia.org/wiki/Daft_Punk".to_string(),
            image_url: "https://example.com/daft.jpg".to_string(),
            image_path: String::new(),
            similar_artists: vec![SimilarArtist {
                name: "Justice".to_string(),
                url: "https://www.deezer.com/artist/1".to_string(),
                image_url: "https://example.com/justice.jpg".to_string(),
            }],
        };

        let t0 = 1_700_000_000;
        cache.insert("Daft Punk", info.clone(), t0);

        // Reload from disk via a fresh ArtistInfoCache instance.
        let reloaded = ArtistInfoCache::with_config(path.clone(), 150, ttl);
        let hit = reloaded
            .get("daft punk", t0 + 100)
            .expect("expected cache hit from disk");
        assert_eq!(hit.name, "Daft Punk");
        assert_eq!(hit.similar_artists.len(), 1);
        assert_eq!(hit.similar_artists[0].name, "Justice");

        // After TTL expires, get() must return None and evict the entry.
        assert!(reloaded.get("Daft Punk", t0 + ttl + 1).is_none());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn artist_cache_evicts_oldest_when_max_entries_reached() {
        let path = temp_cache_path("max");
        let _ = std::fs::remove_file(&path);

        let cache = ArtistInfoCache::with_config(path.clone(), 2, 3600);
        let make = |name: &str| ArtistInfo {
            name: name.to_string(),
            ..ArtistInfo::default()
        };

        cache.insert("Artist A", make("Artist A"), 100);
        cache.insert("Artist B", make("Artist B"), 200);
        cache.insert("Artist C", make("Artist C"), 300);

        assert!(
            cache.get("Artist A", 350).is_none(),
            "oldest should be evicted"
        );
        assert!(cache.get("Artist B", 350).is_some());
        assert!(cache.get("Artist C", 350).is_some());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn encodes_wiki_path_segments() {
        assert_eq!(encode_wiki_path_segment("Daft Punk"), "Daft_Punk");
        assert_eq!(encode_wiki_path_segment("AC/DC"), "AC%2FDC");
    }

    #[test]
    fn deezer_generic_avatar_is_not_a_portrait() {
        assert!(is_deezer_placeholder(
            "https://cdn-images.dzcdn.net/images/artist//1000x1000-000000-80-0-0.jpg"
        ));
        assert!(!is_deezer_placeholder(
            "https://cdn-images.dzcdn.net/images/artist/d436860d1533979131de7c05347420c5/500x500-000000-80-0-0.jpg"
        ));
    }

    #[test]
    fn audiodb_portrait_prefers_thumb_then_cutout() {
        let make = |thumb: &str, cutout: &str| AudioDbArtistItem {
            name: "X".to_string(),
            thumb: thumb.to_string(),
            cutout: cutout.to_string(),
            biography: String::new(),
        };
        assert_eq!(make("t.jpg", "c.png").best_image(), "t.jpg");
        assert_eq!(make("", "c.png").best_image(), "c.png");
        assert_eq!(make("", "").best_image(), "");
    }

    #[test]
    fn image_file_names_are_stable_and_keyed_by_url() {
        let a = image_file_name("https://cdn.example.com/a.jpg?x=1");
        assert_eq!(a, image_file_name("https://cdn.example.com/a.jpg?x=1"));
        assert_eq!(a.len(), 16 + 4);
        assert!(a.ends_with(".jpg"));
        assert_ne!(a, image_file_name("https://cdn.example.com/b.jpg?x=1"));
        assert!(image_file_name("https://cdn.example.com/a.webp").ends_with(".webp"));
        assert!(image_file_name("https://cdn.example.com/a").ends_with(".jpg"));
    }

    fn synthetic_jpeg(size: u32) -> Vec<u8> {
        let rgb = image::RgbImage::from_fn(size, size, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 90)
            .encode(rgb.as_raw(), size, size, ExtendedColorType::Rgb8)
            .expect("encode synthetic jpeg");
        out
    }

    #[test]
    fn portraits_are_downscaled_before_they_reach_the_webview() {
        let shrunk = shrink_portrait(&synthetic_jpeg(1000), "jpg").expect("large portrait shrinks");
        let decoded = image::load_from_memory(&shrunk).expect("decoded shrunk portrait");
        assert_eq!((decoded.width(), decoded.height()), (512, 512));

        assert!(
            shrink_portrait(&synthetic_jpeg(200), "jpg").is_none(),
            "small portraits must keep their original bytes"
        );
    }
}
