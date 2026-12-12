//! External integrations module (owned by `integrations` worker).
//!
//! Responsibilities:
//! - Discord Rich Presence (`discord-rich-presence`)
//!   plus Deezer album cover URL lookup with in-memory LRU/TTL cache.
//! - Synced lyrics via local `.lrc` sidecar + LRCLIB (`https://lrclib.net/api`, header
//!   `Lrclib-Client: Ciacco/<version> (https://github.com/dbqp01)`) + `.lrc` auto-save.
//! - Artist Info via Deezer profile/related artists + Wikipedia biography + 14-day local JSON cache.
//! - Album cover dominant accent color extraction (`image`).

pub mod accent;
pub mod artist_info;
pub mod autoeq;
pub mod discord;
#[cfg(target_os = "windows")]
pub mod local_align;
pub mod lyrics;
pub mod updater;

use std::path::Path;

use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::integrations::artist_info::ArtistInfoCache;
use crate::integrations::autoeq::AutoEqStore;
use crate::integrations::discord::DiscordPresence;
use crate::models::{ArtistInfo, AutoEqModel, AutoEqProfile, LyricsResult, Track};

/// Ciacco's Discord Application Client ID (registered app name: Ciacco).
pub const DISCORD_CLIENT_ID: &str = "1578858998046785639";

/// LRCLIB API base URL.
pub const LRCLIB_BASE_URL: &str = "https://lrclib.net/api";

/// Default cache TTL for artist info JSON files (monthly).
pub const ARTIST_INFO_CACHE_TTL_DAYS: u64 = 30;

#[derive(Debug, Error)]
pub enum IntegrationsError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Integration error: {0}")]
    Message(String),
}

pub type IntegrationsResult<T> = Result<T, IntegrationsError>;

/// RFC-3986 percent-encoding for a single URL path segment.
pub(crate) fn encode_url_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Maximum accepted JSON response body from a remote integration API (2 MiB).
const MAX_JSON_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// Parse a JSON response body, reading it in chunks so an oversized or
/// chunked body cannot exhaust memory.
pub(crate) async fn json_body<T: DeserializeOwned>(mut resp: reqwest::Response) -> Option<T> {
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_JSON_RESPONSE_BYTES as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_JSON_RESPONSE_BYTES {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).ok()
}

pub struct Integrations {
    http: reqwest::Client,
    discord: DiscordPresence,
    artist_cache: ArtistInfoCache,
    autoeq: AutoEqStore,
}

impl Integrations {
    pub fn with_app_data_dir(app_data_dir: &Path) -> Self {
        // Fixed API endpoints never redirect; refusing redirects also keeps the
        // query (title/artist) from being bounced to another host.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let artist_cache = ArtistInfoCache::in_app_data_dir(app_data_dir);
        artist_cache.spawn_portrait_sweep();
        Self {
            http,
            discord: DiscordPresence::new(),
            artist_cache,
            autoeq: AutoEqStore::in_app_data_dir(app_data_dir),
        }
    }

    pub async fn update_discord_presence(
        &self,
        track: Option<&Track>,
        is_playing: bool,
        position_ms: u64,
        source: Option<&str>,
        options: discord::DiscordOptions,
    ) -> IntegrationsResult<()> {
        self.discord
            .update(&self.http, track, is_playing, position_ms, source, options)
            .await
            .map_err(IntegrationsError::Message)
    }

    pub async fn clear_discord_presence(&self) -> IntegrationsResult<()> {
        self.discord.clear().map_err(IntegrationsError::Message)
    }

    pub async fn get_lyrics(
        &self,
        track: &Track,
        db: Option<&crate::db::Database>,
        allow_online: bool,
        save_lrc: bool,
        force: bool,
    ) -> IntegrationsResult<LyricsResult> {
        lyrics::get_lyrics(&self.http, track, db, allow_online, save_lrc, force).await
    }

    /// `refresh_days`: 0 forces a refetch, `None` uses the monthly default.
    pub async fn get_artist_info(
        &self,
        artist_name: &str,
        refresh_days: Option<u32>,
    ) -> IntegrationsResult<ArtistInfo> {
        artist_info::get_artist_info(&self.http, &self.artist_cache, artist_name, refresh_days)
            .await
    }

    pub async fn search_autoeq_models(&self, query: &str) -> IntegrationsResult<Vec<AutoEqModel>> {
        self.autoeq.search(&self.http, query).await
    }

    pub async fn get_autoeq_profile(&self, model_path: &str) -> IntegrationsResult<AutoEqProfile> {
        self.autoeq.profile(&self.http, model_path).await
    }

    pub fn extract_accent_palette(
        &self,
        artwork_path: &str,
    ) -> IntegrationsResult<Option<crate::models::AccentPalette>> {
        accent::extract_accent_palette(artwork_path)
    }
}
