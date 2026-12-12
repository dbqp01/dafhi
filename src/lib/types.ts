export type LoopMode = 'none' | 'all' | 'one';

export type LyricsSource = 'embedded' | 'lrc' | 'lrclib' | 'none';

export type NavSection =
    | 'home'
    | 'highlights'
    | 'albums'
    | 'artists'
    | 'tracks'
    | 'genres'
    | 'folders'
    | 'playlists'
    | 'sync'
    | 'now-playing'
    | 'settings';

export type NowPlayingTab = 'cover' | 'lyrics' | 'artist';

export type NowPlayingBackdropMode = 'blurred' | 'gradient' | 'solid';

export type CoverStyle = 'rounded' | 'square';

export type SleepTimerMode = 'off' | 'track' | `${number}`;

export type FilterKind = 'peak' | 'lowShelf' | 'highShelf';

export interface ParametricFilter {
    kind: FilterKind;
    frequency: number;
    gainDb: number;
    q: number;
}

export interface AutoEqProfile {
    name: string;
    preampDb: number;
    filters: ParametricFilter[];
}

/** Cover palette: the accent plus up to two further distinct hues, for the logo parts. */
export interface AccentPalette {
    accent: string;
    secondary: string | null;
    tertiary: string | null;
}

export interface AutoEqModel {
    name: string;
    /** URL-encoded directory path inside the AutoEq `results/` tree. */
    path: string;
}

export interface EqSettings {
    enabled: boolean;
    preset: string;
    bands: number[]; // 10 bands, -12..12 dB
    autoEq: AutoEqProfile | null;
    autoEqEnabled: boolean;
    bassGainDb: number; // -12..12 dB low shelf
    bassFrequencyHz: number; // 40..250 Hz
    balance: number; // -1 (left) .. 1 (right)
    loudness: boolean; // volume-dependent low/high shelves
}

export interface Track {
    id: number;
    path: string;
    fileName: string;
    title: string;
    artists: string[];
    albumTitle: string;
    albumArtists: string[];
    albumKey: string;
    genres: string[];
    trackNumber: number;
    trackCount: number;
    discNumber: number;
    discCount: number;
    durationMs: number;
    year: number;
    bitRate: number;
    sampleRate: number;
    fileSize: number;
    mimeType: string;
    rating: number;
    love: number;
    playCount: number;
    skipCount: number;
    dateAdded: number;
    dateLastPlayed: number;
    hasLyrics: boolean;
    artworkId: string | null;
    replayGainTrackGain: number | null;
    replayGainTrackPeak: number | null;
    replayGainAlbumGain: number | null;
    replayGainAlbumPeak: number | null;
}

export interface AnalysisFeatures {
    spectralCentroid: number;
    spectralRolloff: number;
    spectralFlux: number;
    zeroCrossingRate: number;
    rmsDb: number;
    tempoConfidence: number;
    keyConfidence: number;
    analyzedMs: number;
}

export interface TrackAnalysis {
    audioHash: string;
    trackPath: string;
    fileSize: number;
    fileMtime: number;
    bpm: number;
    keyRoot: number;
    mode: string;
    key: string;
    energy: number;
    valence: number;
    arousal: number;
    moodLabel: string;
    moodSource: string;
    moodConfidence: number;
    sampled: boolean;
    analyzerVersion: number;
    analyzedAt: number;
    features: AnalysisFeatures;
}

export interface SimilarTrack {
    track: Track;
    score: number;
}

export type JobState = 'queued' | 'running' | 'done' | 'failed' | 'cancelled';

export interface Job {
    id: string;
    kind: string;
    state: JobState;
    progress: number;
    message: string;
    error: string | null;
    trackId: number | null;
    audioHash: string | null;
    createdAt: number;
    updatedAt: number;
}

export interface Album {
    albumKey: string;
    title: string;
    albumArtists: string[];
    artists: string[];
    year: number;
    genres: string[];
    trackCount: number;
    durationMs: number;
    dateAdded: number;
    artworkId: string | null;
}

export interface Artist {
    name: string;
    albumCount: number;
    trackCount: number;
    artworkId: string | null;
}

export interface Genre {
    name: string;
    albumCount: number;
    trackCount: number;
}

export interface Folder {
    id: number;
    path: string;
    showInCollection: boolean;
}

export interface DirectoryEntry {
    name: string;
    path: string;
}

export interface DirectoryListing {
    currentPath: string;
    parentPath: string | null;
    entries: DirectoryEntry[];
    quickPaths: DirectoryEntry[];
}

export interface Playlist {
    name: string;
    path: string;
    folderName: string;
    trackCount: number;
}

/** Everything one library refresh needs, read from a single backend scan. */
export interface LibrarySnapshot {
    folders: Folder[];
    tracks: Track[];
    albums: Album[];
    artists: Artist[];
    genres: Genre[];
    playlists: Playlist[];
    customPlaylists: CustomPlaylist[];
}

export interface CustomPlaylist {
    id: string;
    name: string;
    trackPaths: string[];
    createdAt: number;
}

export interface PlaybackState {
    isPlaying: boolean;
    isPaused: boolean;
    currentTrack: Track | null;
    positionMs: number;
    durationMs: number;
    volume: number;
    isMuted: boolean;
    /** Smoothed output RMS (0..1) for the reactive background. */
    level: number;
    levelLow?: number;
    levelMid?: number;
    levelHigh?: number;
    stereoPan?: number;
    kickImpulse?: number;
}

/** Light polling payload: no Track clone/serialization on every tick. */
export interface PlaybackProgress {
    isPlaying: boolean;
    isPaused: boolean;
    trackId: number | null;
    positionMs: number;
    durationMs: number;
    level: number;
    levelLow?: number;
    levelMid?: number;
    levelHigh?: number;
    stereoPan?: number;
    kickImpulse?: number;
}

export interface LyricWord {
    timeMs: number;
    endMs: number | null;
    text: string;
    /** Timing spread across the line because the source had no word tags. */
    synthetic?: boolean;
}

export interface LyricsLine {
    timeMs: number;
    text: string;
    words: LyricWord[];
}

export interface LyricsResult {
    source: LyricsSource;
    text: string;
    isSynced: boolean;
    lines: LyricsLine[];
    savedLrcPath: string | null;
    /** True when lines carry real word-level timings (A2 tags or local AI alignment). */
    hasWordTiming?: boolean;
    /** Share of reference words the local model could anchor (0..1). */
    alignmentQuality?: number | null;
    /** The local model wrote the lyrics itself (no reference text existed). */
    createdLyrics?: boolean;
    /** Engine the Smart plan actually ran. */
    usedPlan?: LocalSyncPlan | null;
}

export type LocalSyncPlan = 'lite' | 'basic' | 'medium' | 'auto';

export interface LocalAlignStatus {
    supported: boolean;
    ready: boolean;
    /** idle | downloading | extracting | ready | error | unavailable */
    state: string;
    downloadedBytes: number;
    totalBytes: number;
    freeDiskBytes: number;
    error: string | null;
    /** Dedicated GPU found through DXGI, if any. */
    gpuName: string | null;
    gpuVramBytes: number;
    /** NVIDIA GPU able to run the bundled CUDA Whisper build. */
    gpuCuda: boolean;
    mediumSupported: boolean;
    /** cuda | cpu — runtime Whisper will use with the active plan. */
    whisperBackend: 'cuda' | 'cpu';
    /** Integrated GPU (no dedicated VRAM) Whisper falls back from to CPU. */
    gpuIntegrated: string | null;
    gpuIntegratedSharedBytes: number;
    systemRamBytes: number;
    /** Every Whisper model this machine could run, with the compatibility verdict. */
    whisperModels: WhisperModelOption[];
}

export interface WhisperModelOption {
    /** File name inside the whisper install folder (ggml-*.bin). */
    id: string;
    label: string;
    sizeBytes: number;
    downloaded: boolean;
    selected: boolean;
    /** False when this machine cannot run it; `reason` says why. */
    allowed: boolean;
    reason: string | null;
}

export interface SimilarArtist {
    name: string;
    url: string;
    imageUrl: string;
}

export interface ArtistInfo {
    name: string;
    biography: string;
    url: string;
    imageUrl: string;
    /** Local copy of `imageUrl` in the app cache; empty when it could not be stored. */
    imagePath?: string;
    similarArtists: SimilarArtist[];
}

export type ReplayGainMode = 'off' | 'track' | 'album';

export type BloomIntensity = 'off' | 'subtle' | 'intense';

export type BloomStyle = 'bokeh' | 'aurora';

export interface SynesthesiaTuning {
    kickBoost: number;   // 0.5 .. 2.0 (default 1.0)
    flowSpeed: number;   // 0.5 .. 2.0 (default 1.0)
    vibrance: number;    // 0.6 .. 1.6 (default 1.0)
    separation: number;  // 0.0 .. 1.0 (default 0.85)
}

export interface SynesthesiaProfile {
    id: string;
    name: string;
    style: BloomStyle;
    tuning: SynesthesiaTuning;
}

export interface UpdateInfo {
    available: boolean;
    currentVersion: string;
    latestVersion: string;
    releaseNotes: string;
    releaseUrl: string;
    downloadUrl: string | null;
    assetName: string | null;
    assetSize: number | null;
    canAutoInstall: boolean;
}

export interface UpdateProgress {
    downloaded: number;
    total: number | null;
    percent: number | null;
}

export type SyncProfile = 'original' | 'compact192' | 'compact256';

/** Best-effort WAN port mapping (UPnP / NAT-PMP / PCP). */
export interface SyncGatewayInfo {
    available: boolean;
    url: string | null;
    externalIp: string | null;
    externalPort: number;
    localPort: number;
    error: string | null;
}

export interface SyncServerInfo {
    running: boolean;
    url: string | null;
    token: string | null;
    qrSvg: string | null;
    profile: SyncProfile;
    trackCount: number;
    port: number;
    wanUrl: string | null;
    wanQrSvg: string | null;
    gateway: SyncGatewayInfo;
}

export interface SyncPairing {
    url: string;
    token: string;
    /** Public endpoint learned from the PC, tried when the LAN URL fails. */
    remoteUrl: string | null;
    /** A sync was interrupted and should resume on next launch. */
    pendingSync: boolean;
}

/** Remote transport actions the phone can send to the paired PC. */
export type SyncRemoteAction =
    | 'toggle'
    | 'play'
    | 'pause'
    | 'next'
    | 'previous'
    | 'seek'
    | 'volume'
    | 'play-track';

/** `sync-control` event: a paired phone asked this PC to change playback. */
export interface SyncControlEvent {
    action: SyncRemoteAction;
    positionMs?: number;
    volume?: number;
    path?: string;
}

export interface DiscoveredSyncServer {
    name: string;
    url: string;
    token: string;
    version: number;
}

/** Live playback of the paired PC, shown as the ecosystem indicator. */
export interface SyncNowPlaying {
    device: string;
    isPlaying: boolean;
    isPaused: boolean;
    title: string | null;
    artist: string | null;
    album: string | null;
    positionMs: number;
    durationMs: number;
    updatedAt: number;
}

export type SyncStage =
    | 'idle'
    | 'connecting'
    | 'comparing'
    | 'copying'
    | 'applying'
    | 'done'
    | 'error'
    | 'cancelled';

export interface SyncProgress {
    running: boolean;
    stage: SyncStage;
    completedFiles: number;
    totalFiles: number;
    bytesTransferred: number;
    bytesPerSec: number;
    currentFile: string | null;
    error: string | null;
}

export interface SyncResult {
    copied: number;
    skipped: number;
    deleted: number;
    playlistsApplied: number;
    statsApplied: number;
}

/** Logical (DPI-independent) window rectangle persisted by the floating player. */
export interface FloatingBounds {
    x: number;
    y: number;
    width: number;
    height: number;
}

export interface AppSettings {
    theme: 'dark' | 'light' | 'system';
    accentColor: string;
    /** Accent used while following the cover when it yields no usable color. */
    fallbackAccentColor: string;
    followAlbumCoverColor: boolean;
    volume: number;
    /** Nivel al que baja el modo ambiente (0.01–0.30). */
    ambientVolume?: number;
    enableDiscordRichPresence: boolean;
    discordShowCover: boolean;
    discordShowTechnical: boolean;
    discordShowButtons: boolean;
    discordStatusDisplay: 'details' | 'state' | 'name';
    discordIdlePresence: boolean;
    downloadLyricsOnline: boolean;
    saveLyricsToLrc: boolean;
    /** Active on-device level: Lite aligns existing lyrics; Turbo and Studio can also create them. */
    localSyncPlan: LocalSyncPlan;
    /** Whisper model file for Turbo/Smart; '' picks the bundled turbo q5_0. */
    whisperModelId: string;
    /** Second unconstrained pass when the first one anchored too few words. */
    localLyricsRepair: boolean;
    /** Spread line-level lyrics across words for approximate karaoke. */
    karaokeHeuristic: boolean;
    downloadArtistInformation: boolean;
    /** How often cached artist info and its photo refresh; monthly by default. */
    artistInfoRefresh?: 'daily' | 'weekly' | 'monthly';
    gaplessPlayback: boolean;
    equalizer?: EqSettings;
    crossfadeSeconds?: number;
    replayGainMode?: ReplayGainMode;
    bloomIntensity?: BloomIntensity;
    bloomStyle?: BloomStyle;
    liteMode?: boolean;
    autoCheckUpdates?: boolean;
    /** Nombre del dispositivo de salida; null sigue el predeterminado del sistema. */
    outputDevice?: string | null;
    /** Mantiene el servidor LAN encendido entre reinicios (solo Desktop). */
    syncEnabled?: boolean;
    syncProfile?: SyncProfile;
    syncPort?: number;
    syncToken?: string;
    /** Completed onboarding version; 0 shows the first-run tour. */
    onboardingVersion: number;
    /** Reopens the floating player when Ciacco starts (desktop only). */
    floatingPlayerEnabled: boolean;
}
