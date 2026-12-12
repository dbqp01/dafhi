use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LoopMode {
    #[default]
    None,
    All,
    One,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsSource {
    Embedded,
    Lrc,
    Lrclib,
    #[default]
    None,
}

/// Album-cover palette for the multi-tone logo mark. `secondary`/`tertiary`
/// stay `None` when the cover has no other usable hue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccentPalette {
    pub accent: String,
    pub secondary: Option<String>,
    pub tertiary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub file_name: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album_title: String,
    pub album_artists: Vec<String>,
    pub album_key: String,
    pub genres: Vec<String>,
    pub track_number: u32,
    pub track_count: u32,
    pub disc_number: u32,
    pub disc_count: u32,
    pub duration_ms: u64,
    pub year: u32,
    pub bit_rate: u32,
    pub sample_rate: u32,
    pub file_size: u64,
    pub mime_type: String,
    pub rating: i32,
    pub love: i32,
    pub play_count: i32,
    pub skip_count: i32,
    pub date_added: i64,
    pub date_last_played: i64,
    pub has_lyrics: bool,
    pub artwork_id: Option<String>,
    pub replay_gain_track_gain: Option<f64>,
    pub replay_gain_track_peak: Option<f64>,
    pub replay_gain_album_gain: Option<f64>,
    pub replay_gain_album_peak: Option<f64>,
}

/// Scalar DSP features stored in `TrackAnalysis.FeaturesJson`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisFeatures {
    pub spectral_centroid: f32,
    pub spectral_rolloff: f32,
    pub spectral_flux: f32,
    pub zero_crossing_rate: f32,
    pub rms_db: f32,
    pub tempo_confidence: f32,
    pub key_confidence: f32,
    /// Milliseconds actually decoded (less than the track on sampled analysis).
    pub analyzed_ms: u64,
}

/// Cached result of the local DSP analyzer, keyed by `AudioHash`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackAnalysis {
    pub audio_hash: String,
    pub track_path: String,
    pub file_size: i64,
    pub file_mtime: i64,
    pub bpm: f32,
    pub key_root: u8,
    pub mode: String,
    /// Note + mode, e.g. `"A minor"`.
    pub key: String,
    pub energy: f32,
    pub valence: f32,
    pub arousal: f32,
    pub mood_label: String,
    /// Where the mood came from: `"dsp"`, `"llm:qwen-8b"`, ...
    pub mood_source: String,
    pub mood_confidence: f32,
    pub sampled: bool,
    pub analyzer_version: u32,
    pub analyzed_at: i64,
    pub features: AnalysisFeatures,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarTrack {
    pub track: Track,
    pub score: f32,
}

pub fn key_label(key_root: u8, mode: &str) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{} {}", NAMES[(key_root % 12) as usize], mode)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub album_key: String,
    pub title: String,
    pub album_artists: Vec<String>,
    pub artists: Vec<String>,
    pub year: u32,
    pub genres: Vec<String>,
    pub track_count: u32,
    pub duration_ms: u64,
    pub date_added: i64,
    pub artwork_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub name: String,
    pub album_count: u32,
    pub track_count: u32,
    pub artwork_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    pub name: String,
    pub album_count: u32,
    pub track_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub show_in_collection: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<DirectoryEntry>,
    pub quick_paths: Vec<DirectoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub name: String,
    pub path: String,
    pub folder_name: String,
    pub track_count: u32,
}

/// A playlist the app owns and edits as an `.m3u8` file on disk.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CustomPlaylist {
    pub name: String,
    /// The file path doubles as the renderer's stable playlist id.
    #[serde(rename = "id")]
    pub path: String,
    pub track_paths: Vec<String>,
    pub created_at: i64,
}

/// One library read shared by every collection view: folders, tracks, playlists
/// and the album/artist/genre lists derived from that same `Vec<Track>`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub folders: Vec<Folder>,
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub genres: Vec<Genre>,
    pub playlists: Vec<Playlist>,
    pub custom_playlists: Vec<CustomPlaylist>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackState {
    pub is_playing: bool,
    pub is_paused: bool,
    pub current_track: Option<Track>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub is_muted: bool,
    /// Smoothed RMS of the audio actually leaving the mixer (0..1), for reactive UI.
    pub level: f32,
    /// Per-band smoothed RMS (0..1) for 3-band reactive bloom (lows / mids / highs).
    pub level_low: f32,
    pub level_mid: f32,
    pub level_high: f32,
    /// Smoothed mid/high stereo balance (-1 = left, +1 = right) for spatial blooms.
    pub stereo_pan: f32,
    /// Instantaneous bass-onset impulse (0..1) for zero-lag kick-reactive visuals.
    #[serde(default)]
    pub kick_impulse: f32,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            is_playing: false,
            is_paused: false,
            current_track: None,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.75,
            is_muted: false,
            level: 0.0,
            level_low: 0.0,
            level_mid: 0.0,
            level_high: 0.0,
            stereo_pan: 0.0,
            kick_impulse: 0.0,
        }
    }
}

/// Cheap polling payload: position and output level without cloning/serializing the
/// full `Track` on every tick. The full state is only fetched on track/play changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgress {
    pub is_playing: bool,
    pub is_paused: bool,
    pub track_id: Option<i64>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub level: f32,
    pub level_low: f32,
    pub level_mid: f32,
    pub level_high: f32,
    pub stereo_pan: f32,
    #[serde(default)]
    pub kick_impulse: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub time_ms: u64,
    /// End of the word when the singer holds it (sustained vowels) or pauses.
    #[serde(default)]
    pub end_ms: Option<u64>,
    pub text: String,
    /// Timing spread across the line because the source had no word tags.
    #[serde(default)]
    pub synthetic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LyricsLine {
    pub time_ms: u64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub source: LyricsSource,
    pub text: String,
    pub is_synced: bool,
    pub lines: Vec<LyricsLine>,
    pub saved_lrc_path: Option<String>,
    /// True when lines carry real word-level timings (A2 tags or local AI alignment).
    #[serde(default)]
    pub has_word_timing: bool,
    /// Share of reference words the local model could anchor (0..1).
    #[serde(default)]
    pub alignment_quality: Option<f32>,
    /// The local model wrote the lyrics itself (no reference text existed).
    #[serde(default)]
    pub created_lyrics: bool,
    /// Engine the Smart plan actually ran (only set by the local aligner).
    #[serde(default)]
    pub used_plan: Option<LocalSyncPlan>,
}

/// On-device lyric engine: every level aligns with wav2vec2 CTC; Turbo can
/// also write the lyric with Whisper turbo, Studio with large-v3 on a
/// dedicated NVIDIA GPU; Auto starts with Turbo and escalates to Studio when
/// the song needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LocalSyncPlan {
    #[default]
    Lite,
    Basic,
    Medium,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LocalAlignStatus {
    pub supported: bool,
    pub ready: bool,
    /// idle | downloading | extracting | ready | error
    pub state: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub free_disk_bytes: u64,
    pub error: Option<String>,
    /// Dedicated GPU found through DXGI, if any.
    #[serde(default)]
    pub gpu_name: Option<String>,
    #[serde(default)]
    pub gpu_vram_bytes: u64,
    /// NVIDIA GPU able to run the bundled CUDA Whisper build.
    #[serde(default)]
    pub gpu_cuda: bool,
    /// Medium needs a dedicated CUDA GPU with enough VRAM.
    #[serde(default)]
    pub medium_supported: bool,
    /// cuda | cpu — which Whisper runtime the active plan will use.
    #[serde(default)]
    pub whisper_backend: String,
    /// Integrated GPU (no dedicated VRAM) that Whisper falls back from to CPU.
    #[serde(default)]
    pub gpu_integrated: Option<String>,
    #[serde(default)]
    pub gpu_integrated_shared_bytes: u64,
    #[serde(default)]
    pub system_ram_bytes: u64,
    /// Every Whisper model this machine could run, with the compatibility verdict.
    #[serde(default)]
    pub whisper_models: Vec<WhisperModelOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WhisperModelOption {
    /// File name inside the whisper install folder (`ggml-*.bin`).
    pub id: String,
    pub label: String,
    pub size_bytes: u64,
    pub downloaded: bool,
    pub selected: bool,
    /// False when this machine cannot run it; `reason` says why.
    pub allowed: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SimilarArtist {
    pub name: String,
    pub url: String,
    pub image_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtistInfo {
    pub name: String,
    pub biography: String,
    pub url: String,
    pub image_url: String,
    /// Local copy of `image_url` in the app cache; empty when it could not be stored.
    #[serde(default)]
    pub image_path: String,
    pub similar_artists: Vec<SimilarArtist>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterKind {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParametricFilter {
    pub kind: FilterKind,
    pub frequency: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for ParametricFilter {
    fn default() -> Self {
        Self {
            kind: FilterKind::Peak,
            frequency: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }
    }
}

/// Parsed AutoEQ/Wavelet correction curve, applied as its own DSP chain so it
/// never overwrites the manual 10-band equalizer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqProfile {
    pub name: String,
    pub preamp_db: f32,
    pub filters: Vec<ParametricFilter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqModel {
    pub name: String,
    /// URL-encoded directory path inside the AutoEq `results/` tree.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqSettings {
    pub enabled: bool,
    pub preset: String,
    pub bands: [f32; 10],
    #[serde(default)]
    pub auto_eq: Option<AutoEqProfile>,
    #[serde(default)]
    pub auto_eq_enabled: bool,
    #[serde(default)]
    pub bass_gain_db: f32,
    #[serde(default = "default_bass_frequency_hz")]
    pub bass_frequency_hz: f32,
    #[serde(default)]
    pub balance: f32,
    /// Volume-dependent low/high shelves that keep the perceived balance at
    /// low listening levels. Missing in older settings files: on by default.
    #[serde(default = "default_loudness_enabled")]
    pub loudness: bool,
}

fn default_bass_frequency_hz() -> f32 {
    105.0
}

fn default_loudness_enabled() -> bool {
    true
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: "Flat".to_string(),
            bands: [0.0; 10],
            auto_eq: None,
            auto_eq_enabled: false,
            bass_gain_db: 0.0,
            bass_frequency_hz: default_bass_frequency_hz(),
            balance: 0.0,
            loudness: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReplayGainMode {
    #[default]
    Off,
    Track,
    Album,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BloomIntensity {
    Off,
    Subtle,
    #[default]
    Intense,
}

/// Which activity field Discord shows in the member list ("Listening to …").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DiscordStatusDisplay {
    #[default]
    Details,
    State,
    Name,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub accent_color: String,
    /// Accent used while following the cover when it yields no usable color.
    #[serde(default = "default_fallback_accent_color")]
    pub fallback_accent_color: String,
    pub follow_album_cover_color: bool,
    pub volume: f32,
    pub enable_discord_rich_presence: bool,
    // Mandatory defaults: settings files written before these fields must keep loading.
    #[serde(default = "default_true")]
    pub discord_show_cover: bool,
    #[serde(default = "default_true")]
    pub discord_show_technical: bool,
    #[serde(default = "default_true")]
    pub discord_show_buttons: bool,
    #[serde(default)]
    pub discord_status_display: DiscordStatusDisplay,
    #[serde(default)]
    pub discord_idle_presence: bool,
    pub download_lyrics_online: bool,
    pub save_lyrics_to_lrc: bool,
    /// Active on-device tier: `lite` aligns existing lyrics, `basic` can also create them.
    #[serde(default)]
    pub local_sync_plan: LocalSyncPlan,
    /// Whisper model file for Turbo/Smart (empty picks the bundled turbo q5_0).
    #[serde(default)]
    pub whisper_model_id: String,
    /// Re-aligns without the LRC line times when the first pass anchored too
    /// few words (bad .lrc timings).
    #[serde(default = "default_true")]
    pub local_lyrics_repair: bool,
    /// Spread line-level lyrics across words for approximate karaoke.
    #[serde(default = "default_true")]
    pub karaoke_heuristic: bool,
    pub download_artist_information: bool,
    /// How often cached artist info and its photo refresh: daily | weekly | monthly.
    #[serde(default = "default_artist_info_refresh")]
    pub artist_info_refresh: String,
    pub gapless_playback: bool,
    #[serde(default)]
    pub equalizer: EqSettings,
    #[serde(default)]
    pub crossfade_seconds: u32,
    // Mandatory default: settings files written before this field must keep loading.
    #[serde(default)]
    pub replay_gain_mode: ReplayGainMode,
    #[serde(default)]
    pub bloom_intensity: BloomIntensity,
    #[serde(default = "default_bloom_style")]
    pub bloom_style: String,
    #[serde(default)]
    pub lite_mode: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    /// Preferred audio output device name; `None` follows the system default.
    #[serde(default)]
    pub output_device: Option<String>,
    /// Keep the LAN sync server running across restarts (Desktop only).
    #[serde(default)]
    pub sync_enabled: bool,
    #[serde(default)]
    pub sync_profile: SyncProfile,
    #[serde(default = "default_sync_port")]
    pub sync_port: u16,
    /// Stable bearer token so a paired device keeps working after a restart.
    #[serde(default)]
    pub sync_token: String,
    /// Completed onboarding version; 0 shows the first-run tour. Settings files
    /// written before this field existed default to 1 so updates do not onboard again.
    #[serde(default = "default_onboarding_version")]
    pub onboarding_version: u32,
    /// Reopens the always-on-top floating player when Ciacco starts (desktop only).
    #[serde(default)]
    pub floating_player_enabled: bool,
}

fn default_onboarding_version() -> u32 {
    1
}

fn default_bloom_style() -> String {
    "bokeh".to_string()
}

fn default_artist_info_refresh() -> String {
    "monthly".to_string()
}

fn default_fallback_accent_color() -> String {
    "#8a8a8a".to_string()
}

fn default_sync_port() -> u16 {
    47_823
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            accent_color: "#ededed".to_string(),
            fallback_accent_color: default_fallback_accent_color(),
            follow_album_cover_color: true,
            volume: 0.75,
            enable_discord_rich_presence: true,
            discord_show_cover: true,
            discord_show_technical: true,
            discord_show_buttons: true,
            discord_status_display: DiscordStatusDisplay::Details,
            discord_idle_presence: false,
            download_lyrics_online: true,
            save_lyrics_to_lrc: true,
            local_sync_plan: LocalSyncPlan::Lite,
            whisper_model_id: String::new(),
            local_lyrics_repair: true,
            karaoke_heuristic: true,
            download_artist_information: true,
            artist_info_refresh: default_artist_info_refresh(),
            gapless_playback: true,
            equalizer: EqSettings::default(),
            crossfade_seconds: 0,
            replay_gain_mode: ReplayGainMode::Off,
            bloom_intensity: BloomIntensity::Intense,
            bloom_style: default_bloom_style(),
            lite_mode: false,
            auto_check_updates: true,
            output_device: None,
            sync_enabled: false,
            sync_profile: SyncProfile::Original,
            sync_port: default_sync_port(),
            sync_token: String::new(),
            onboarding_version: 0,
            floating_player_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub release_url: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub can_auto_install: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SyncProfile {
    #[default]
    Original,
    Compact192,
    Compact256,
}

/// A LAN sync server found over mDNS, ready to pair without scanning the QR.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredSyncServer {
    pub name: String,
    pub url: String,
    pub token: String,
    pub version: u32,
}

/// Live playback exposed over LAN sync so paired devices can show the
/// ecosystem ("reproduciendo en <PC>") without sharing control.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncNowPlaying {
    pub device: String,
    pub is_playing: bool,
    pub is_paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub updated_at: i64,
}

/// State of the best-effort WAN port mapping (UPnP / NAT-PMP / PCP) that keeps
/// the sync server reachable outside the LAN while it runs.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncGatewayInfo {
    pub available: bool,
    pub url: Option<String>,
    pub external_ip: Option<String>,
    pub external_port: u16,
    pub local_port: u16,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncServerInfo {
    pub running: bool,
    pub url: Option<String>,
    pub token: Option<String>,
    pub qr_svg: Option<String>,
    pub profile: SyncProfile,
    pub track_count: usize,
    pub port: u16,
    /// Public pairing URL once the router mapping is active.
    #[serde(default)]
    pub wan_url: Option<String>,
    #[serde(default)]
    pub wan_qr_svg: Option<String>,
    #[serde(default)]
    pub gateway: SyncGatewayInfo,
}

/// Remote transport request accepted by `POST /control` (phone -> PC).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncControlRequest {
    pub action: String,
    #[serde(default)]
    pub position_ms: Option<u64>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub serve_rel_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub running: bool,
    pub stage: String,
    pub completed_files: usize,
    pub total_files: usize,
    pub bytes_transferred: u64,
    pub bytes_per_sec: f64,
    pub current_file: Option<String>,
    pub error: Option<String>,
}

impl Default for SyncProgress {
    fn default() -> Self {
        Self {
            running: false,
            stage: "idle".to_string(),
            completed_files: 0,
            total_files: 0,
            bytes_transferred: 0,
            bytes_per_sec: 0.0,
            current_file: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub copied: usize,
    pub skipped: usize,
    pub deleted: usize,
    pub playlists_applied: usize,
    pub stats_applied: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncTrackStats {
    pub rating: i32,
    pub love: i32,
    pub play_count: i32,
    pub skip_count: i32,
    pub date_last_played: i64,
}
