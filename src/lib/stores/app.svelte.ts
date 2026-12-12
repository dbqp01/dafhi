import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import {
    addFolder,
    cancelLanSyncClientCmd,
    cancelLocalAlignDownloadCmd,
    checkForUpdatesCmd,
    clearDiscordPresenceCmd,
    createPlaylist as createPlaylistCmd,
    deletePlaylist as deletePlaylistCmd,
    renamePlaylist as renamePlaylistCmd,
    setPlaylistTracks as setPlaylistTracksCmd,
    updateTrayCmd,
    alignLyricsLocalCmd,
    discoverLanSyncServersCmd,
    extractAccentPaletteCmd,
    forgetSyncPairingCmd,
    getArtistInfoCmd,
    getEqualizerCmd,
    getLanSyncStatusCmd,
    getLibrarySnapshot,
    getLovedTracksCmd,
    getLyricsCmd,
    getMostPlayedCmd,
    getPlaybackProgressCmd,
    getPlaybackStateCmd,
    getPlaylistEntries,
    getRecentlyPlayedCmd,
    getSettingsCmd,
    indexLibrary,
    installUpdateCmd,
    isTauriRuntime,
    loadSyncPairingCmd,
    localAlignStatusCmd,
    closeFloatingPlayerCmd,
    openExternalUrl,
    openFloatingPlayerCmd,
    pausePlaybackCmd,
    playTrackCmd,
    preloadNextTrackCmd,
    prepareLocalAlignCmd,
    saveLyricsTimingCmd,
    recordTrackPlayCmd,
    recordTrackSkipCmd,
    removeFolder,
    removeLocalAlignModelCmd,
    resolveArtworkUrl,
    resumePlaybackCmd,
    saveSyncPairingCmd,
    seekPlaybackCmd,
    sendLanSyncControlCmd,
    setRestoredTrackCmd,
    setAudioMeterEnabledCmd,
    setEqualizerCmd,
    setTrackLove,
    setTrackRating,
    setVolumeCmd,
    startLanSyncClientCmd,
    startLanSyncServerCmd,
    stopLanSyncServerCmd,
    stopPlaybackCmd,
    takePendingOpenFilesCmd,
    updateDiscordPresenceCmd,
    updateSettingsCmd,
} from '../api';
import { readFloatingBounds } from '../floating/floating-bounds';
import {
    AMOLED_SURFACES,
    ambientTokens,
    brandPartColors,
    calibrateAccentTokens,
    inkFloor,
    getThemePreset,
    NEUTRAL_ACCENT,
    type ThemePresetId,
} from '../color';
import {
    MAX_STORED_QUEUE,
    moveQueueIndex,
    queueWindow,
    removeQueueIndex,
    restoredQueueIndex,
} from '../queue-math';
import { didNativeNextAdvance, planNext, planPrev, preloadIndex, resolveQueueAdvance } from '../playback-machine';
import { pathKey } from '../playlist-match';
import { isAndroidUA } from '../mobile';
import { sleepTimerRemainingSec } from '../sleep-timer';
import type {
    AccentPalette,
    Album,
    AppSettings,
    Artist,
    ArtistInfo,
    AutoEqProfile,
    BloomIntensity,
    BloomStyle,
    CoverStyle,
    CustomPlaylist,
    DiscoveredSyncServer,
    EqSettings,
    Folder,
    Genre,
    LocalAlignStatus,
    LoopMode,
    LyricsLine,
    LyricsResult,
    NavSection,
    NowPlayingBackdropMode,
    NowPlayingTab,
    PlaybackState,
    Playlist,
    SleepTimerMode,
    SyncControlEvent,
    SyncPairing,
    SyncProfile,
    SyncProgress,
    SyncResult,
    SyncServerInfo,
    SynesthesiaProfile,
    SynesthesiaTuning,
    Track,
    UpdateInfo,
    UpdateProgress,
} from '../types';

const CUSTOM_PLAYLISTS_KEY = 'ciacco.customPlaylists.v1';
const SETTINGS_STORAGE_KEY = 'ciacco.settings.v1';
const THEME_PRESET_STORAGE_KEY = 'ciacco.themePreset.v1';
const BACKDROP_MODE_KEY = 'ciacco.backdropMode.v1';
const COVER_STYLE_KEY = 'ciacco.coverStyle.v1';
const SYNESTHESIA_TUNING_KEY = 'ciacco.synesthesiaTuning.v1';

const EMPTY_SYNC_SERVER: SyncServerInfo = {
    running: false,
    url: null,
    token: null,
    qrSvg: null,
    profile: 'original',
    trackCount: 0,
    port: 0,
    wanUrl: null,
    wanQrSvg: null,
    gateway: {
        available: false,
        url: null,
        externalIp: null,
        externalPort: 0,
        localPort: 0,
        error: null,
    },
};
const SYNESTHESIA_PROFILES_KEY = 'ciacco.synesthesiaProfiles.v1';
const MAX_SYNESTHESIA_PROFILES = 12;
const ARTIST_IMAGES_KEY = 'ciacco.artist-images.v1';
// Musicolet-style playback session: queue, order, shuffle state and position survive
// app death (Android WebView may be killed without a beforeunload), always restored paused.
const PLAYBACK_SESSION_KEY = 'ciacco.playbackSession.v1';
const LEGACY_PLAYBACK_SESSION_KEY = '{{SECRET_8nq2wz3r}}';

// Tiny companion to the session snapshot: written by the 10 s playing-clock tick so a
// large queue is not re-serialized on the UI thread while nothing but time changes.
const PLAYBACK_POSITION_KEY = `${PLAYBACK_SESSION_KEY}:position`;

interface StoredPlaybackSession {
    queuePaths: string[];
    originalPaths: string[];
    queueIndex: number;
    trackPath: string | null;
    isShuffled: boolean;
    loopMode: LoopMode;
    positionMs: number;
}

interface StoredPlaybackPosition {
    trackPath: string;
    positionMs: number;
}

interface SyncJob {
    running: boolean;
    total: number;
    done: number;
    failed: number;
    skipped: number;
    created: number;
    current: string | null;
    cancelled: boolean;
}

function localAlignErrorText(error: unknown): string {
    const message =
        typeof error === 'string' ? error : error instanceof Error ? error.message : '';
    if (/espacio libre/i.test(message)) return message;
    if (/no ASCII/i.test(message)) return message;
    if (/suficiente voz/i.test(message)) return message;
    if (/SHA-256|dañado/i.test(message)) {
        return 'El archivo del modelo se descargó dañado. Inténtalo de nuevo.';
    }
    if (/Sincronización cancelada/i.test(message)) return 'Sincronización cancelada.';
    if (/invalid_lrc/i.test(message)) return 'La letra editada no tiene líneas válidas.';
    if (/backup_failed/i.test(message)) return 'No se pudo crear la copia de seguridad del .lrc.';
    if (/no_writable_store/i.test(message)) return 'No se pudo guardar la letra en este equipo.';
    if (/cancelada/i.test(message)) return 'Descarga cancelada.';
    if (/descarg|HTTP|conexión|interrumpi/i.test(message)) {
        return 'No se pudo descargar el modelo local. Revisa tu conexión e inténtalo de nuevo.';
    }
    if (/ninguna palabra|no coincidió/i.test(message)) {
        return 'El modelo no pudo alinear esta canción: la letra y el audio no coinciden lo suficiente.';
    }
    if (/referencia/i.test(message)) return message;
    if (/modelo de voz|wav2vec2|ONNX|reconocedor|Whisper/i.test(message)) {
        return 'El motor local no pudo arrancar. Revisa la instalación en Letras.';
    }
    if (isAndroidUA || /no está disponible|solo.*windows|unsupported/i.test(message)) {
        return 'El alineado local con IA solo está disponible en PC; sincroniza tus .lrc desde PC por LAN.';
    }
    return 'El modelo local no pudo alinear esta canción.';
}

const DEFAULT_EQ: EqSettings = {
    enabled: false,
    preset: 'Flat',
    bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    autoEq: null,
    autoEqEnabled: false,
    bassGainDb: 0,
    bassFrequencyHz: 105,
    balance: 0,
    loudness: true,
};

const DEFAULT_SETTINGS: AppSettings = {
    theme: 'dark',
    accentColor: '#ededed',
    fallbackAccentColor: NEUTRAL_ACCENT,
    followAlbumCoverColor: true,
    volume: 0.75,
    ambientVolume: 0.05,
    enableDiscordRichPresence: true,
    discordShowCover: true,
    discordShowTechnical: true,
    discordShowButtons: true,
    discordStatusDisplay: 'details',
    discordIdlePresence: false,
    downloadLyricsOnline: true,
    saveLyricsToLrc: true,
    localSyncPlan: 'lite',
    whisperModelId: '',
    localLyricsRepair: true,
    karaokeHeuristic: true,
    downloadArtistInformation: true,
    artistInfoRefresh: 'monthly',
    gaplessPlayback: true,
    equalizer: { ...DEFAULT_EQ, bands: [...DEFAULT_EQ.bands] },
    crossfadeSeconds: 0,
    replayGainMode: 'off',
    bloomIntensity: 'intense',
    bloomStyle: 'bokeh',
    liteMode: false,
    autoCheckUpdates: true,
    outputDevice: null,
    syncEnabled: false,
    syncProfile: 'original',
    syncPort: 47823,
    syncToken: '',
    onboardingVersion: 0,
    floatingPlayerEnabled: false,
};

class ReactivePlaybackState implements PlaybackState {
    isPlaying = $state(false);
    isPaused = $state(false);
    currentTrack = $state.raw<Track | null>(null);
    positionMs = $state(0);
    durationMs = $state(0);
    volume = $state(0.75);
    isMuted = $state(false);
    level = $state(0);
    levelLow = $state(0);
    // Read directly by BloomCanvas's rAF loop; keeping them non-reactive avoids 18 Hz Svelte churn.
    levelMid = 0;
    levelHigh = 0;
    stereoPan = 0;
    kickImpulse = 0;
    isShuffled = $state(false);
    loopMode = $state<LoopMode>('none');
    queue = $state.raw<Track[]>([]);
    queueIndex = $state<number | null>(null);
}

function loadStoredJson<T>(key: string, fallback: T, legacyKeys: readonly string[] = []): T {
    if (typeof localStorage === 'undefined') return fallback;
    try {
        const raw = localStorage.getItem(key);
        if (raw) return JSON.parse(raw) as T;
        for (const legacyKey of legacyKeys) {
            const legacyRaw = localStorage.getItem(legacyKey);
            if (!legacyRaw) continue;
            const parsed = JSON.parse(legacyRaw) as T;
            if (saveStoredJson(key, parsed)) {
                try {
                    localStorage.removeItem(legacyKey);
                } catch {
                    // Ignore removal errors
                }
            }
            return parsed;
        }
        return fallback;
    } catch {
        return fallback;
    }
}

function saveStoredJson(key: string, value: unknown): boolean {
    if (typeof localStorage === 'undefined') return false;
    try {
        localStorage.setItem(key, JSON.stringify(value));
        return true;
    } catch {
        // Ignore storage quota errors
        return false;
    }
}

function loadInitialThemePreset(): ThemePresetId {
    const raw = loadStoredJson<string>(THEME_PRESET_STORAGE_KEY, 'ciacco', [
        'dafhi.themePreset.v1',
        'dopamine.themePreset.v1',
    ]);
    if (raw === 'dafhi') {
        saveStoredJson(THEME_PRESET_STORAGE_KEY, 'ciacco');
        return 'ciacco';
    }
    return getThemePreset(raw).id;
}

export const DEFAULT_SYNESTHESIA_TUNING: SynesthesiaTuning = {
    kickBoost: 1,
    flowSpeed: 1,
    vibrance: 1,
    separation: 0.85,
};

function clampSynesthesiaTuning(
    raw: Partial<SynesthesiaTuning> | null | undefined,
    base: SynesthesiaTuning = DEFAULT_SYNESTHESIA_TUNING,
): SynesthesiaTuning {
    return {
        kickBoost: clampNumber(raw?.kickBoost, 0.5, 2.0, base.kickBoost),
        flowSpeed: clampNumber(raw?.flowSpeed, 0.5, 2.0, base.flowSpeed),
        vibrance: clampNumber(raw?.vibrance, 0.6, 1.6, base.vibrance),
        separation: clampNumber(raw?.separation, 0.0, 1.0, base.separation),
    };
}

function loadStoredTuning(): SynesthesiaTuning {
    return clampSynesthesiaTuning(
        loadStoredJson<Partial<SynesthesiaTuning> | null>(SYNESTHESIA_TUNING_KEY, null),
    );
}

function loadStoredProfiles(): SynesthesiaProfile[] {
    const raw = loadStoredJson<unknown>(SYNESTHESIA_PROFILES_KEY, []);
    if (!Array.isArray(raw)) return [];
    const out: SynesthesiaProfile[] = [];
    for (const item of raw) {
        if (!item || typeof item !== 'object') continue;
        const rec = item as Partial<SynesthesiaProfile>;
        const id = typeof rec.id === 'string' && rec.id.trim() ? rec.id.trim() : '';
        const name = typeof rec.name === 'string' && rec.name.trim() ? rec.name.trim() : '';
        if (!id || !name) continue;
        out.push({
            id,
            name,
            style: rec.style === 'aurora' ? 'aurora' : 'bokeh',
            tuning: clampSynesthesiaTuning(rec.tuning),
        });
        if (out.length >= MAX_SYNESTHESIA_PROFILES) break;
    }
    return out;
}

function clampVolume(value: unknown, fallback = DEFAULT_SETTINGS.volume): number {
    if (typeof value !== 'number' || !Number.isFinite(value)) return fallback;
    return Math.max(0, Math.min(1, value));
}

function clampNumber(value: unknown, min: number, max: number, fallback: number): number {
    if (typeof value !== 'number' || !Number.isFinite(value)) return fallback;
    return Math.max(min, Math.min(max, value));
}

// Runs on every load and save so settings written before AutoEQ/Bass Tuner /
// Balance existed still produce a complete EqSettings.
function normalizeEq(eq: Partial<EqSettings> | null | undefined): EqSettings {
    const source = eq ?? DEFAULT_EQ;
    const bands = Array.isArray(source.bands)
        ? source.bands
              .slice(0, 10)
              .map((band) =>
                  Math.max(
                      -12,
                      Math.min(
                          12,
                          Math.round((Number.isFinite(band) ? band : 0) * 2) / 2,
                      ),
                  ),
              )
        : [];
    while (bands.length < 10) bands.push(0);

    const rawAuto = source.autoEq;
    const autoEq: AutoEqProfile | null =
        rawAuto && Array.isArray(rawAuto.filters) && rawAuto.filters.length > 0
            ? {
                  name:
                      typeof rawAuto.name === 'string' && rawAuto.name.trim()
                          ? rawAuto.name
                          : 'AutoEQ',
                  preampDb: clampNumber(rawAuto.preampDb, -24, 12, 0),
                  filters: rawAuto.filters.slice(0, 20).map((filter) => ({
                      kind:
                          filter.kind === 'lowShelf' || filter.kind === 'highShelf'
                              ? filter.kind
                              : 'peak',
                      frequency: clampNumber(filter.frequency, 10, 20000, 1000),
                      gainDb: clampNumber(filter.gainDb, -24, 24, 0),
                      q: clampNumber(filter.q, 0.1, 10, 1),
                  })),
              }
            : null;

    return {
        enabled: !!source.enabled,
        preset: typeof source.preset === 'string' && source.preset ? source.preset : 'Flat',
        bands,
        autoEq,
        autoEqEnabled: !!source.autoEqEnabled && autoEq !== null,
        bassGainDb: clampNumber(source.bassGainDb, -12, 12, 0),
        bassFrequencyHz: clampNumber(source.bassFrequencyHz, 40, 250, 105),
        balance: clampNumber(source.balance, -1, 1, 0),
        loudness: source.loudness !== false,
    };
}

// Fold accents and case so "cancion" matches "Canción". Memoized: the same
// artist/album strings repeat across a big library and every keystroke refilters.
const foldCache = new Map<string, string>();
function foldText(value: string): string {
    return value.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase();
}
function foldSearchText(value: string): string {
    const hit = foldCache.get(value);
    if (hit !== undefined) return hit;
    const folded = foldText(value);
    setCapped(foldCache, value, folded, 20_000);
    return folded;
}

function sameTrack(a: Track, b: Track): boolean {
    return a.id === b.id && a.path === b.path;
}

// Map keeps insertion order, so this evicts the oldest entries past the cap.
function setCapped<T>(map: Map<string, T>, key: string, value: T, max: number): void {
    map.set(key, value);
    for (const oldest of map.keys()) {
        if (map.size <= max) break;
        map.delete(oldest);
    }
}

const trackCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const MAX_LYRICS_CACHE = 200;
const MAX_ARTIST_INFO_CACHE = 100;
const MAX_ARTIST_IMAGE_CACHE = 400;
const MAX_ACCENT_CACHE = 500;

class AppStore {
    // Navigation & UI
    activeSection = $state<NavSection>('home');
    nowPlayingTab = $state<NowPlayingTab>('cover');
    searchQuery = $state('');
    queueDrawerOpen = $state(false);
    eqModalOpen = $state(false);
    shortcutsModalOpen = $state(false);
    miniPlayerMode = $state(false);
    /** The separate always-on-top window is alive (desktop only). */
    floatingPlayerOpen = $state(false);
    /**
     * Gates the cover crossfade and entry animations in the player views. View
     * transitions were removed (black flash in WebView2), so this stays false.
     */
    viewTransitionActive = false;
    /**
     * Viewport rect of the playback-bar cover that opened Now Playing. Consumed
     * once by NowPlayingView for the cover's rise-and-grow flight.
     */
    coverFlipOrigin: DOMRect | null = null;
    /** Hero cover rect captured on exit; the footer cover flies back down into place. */
    coverReturnRect: DOMRect | null = null;
    /** Hero cover rect captured when entering the mini player; its cover flies in. */
    miniCoverOrigin: DOMRect | null = null;
    /** Album card cover rect; the album detail cover flies from it into the pane. */
    albumFlipOrigin: DOMRect | null = null;
    selectedAlbumKey = $state<string | null>(null);
    selectedArtistName = $state<string | null>(null);
    selectedGenreName = $state<string | null>(null);
    selectedFolderPath = $state<string | null>(null);
    selectedPlaylistId = $state<string | null>(null);

    // Android hardware back: the mounted view registers what its own back closes.
    // A stack because overlays (onboarding) can sit above a view that stays mounted.
    private viewBackHandlers: (() => boolean)[] = [];

    // Track context menu (singleton to preserve 60fps virtualized scrolling)
    contextMenuTrack = $state.raw<Track | null>(null);
    contextMenuList = $state.raw<Track[] | undefined>(undefined);
    contextMenuPos = $state<{ x: number; y: number } | null>(null);

    // Subtle toast feedback
    toastMessage = $state<string | null>(null);
    toastActionLabel = $state<string | null>(null);
    private toastAction: (() => void) | null = null;
    private toastTimer: ReturnType<typeof setTimeout> | null = null;

    // Library (shallow $state.raw avoids deep-proxying thousands of Track objects)
    tracks = $state.raw<Track[]>([]);
    albums = $state.raw<Album[]>([]);
    artists = $state.raw<Artist[]>([]);
    genres = $state.raw<Genre[]>([]);
    folders = $state.raw<Folder[]>([]);
    backendPlaylists = $state.raw<Playlist[]>([]);
    recentlyPlayed = $state.raw<Track[]>([]);
    mostPlayed = $state.raw<Track[]>([]);
    lovedTracks = $state.raw<Track[]>([]);
    customPlaylists = $state<CustomPlaylist[]>(
        loadStoredJson<CustomPlaylist[]>(CUSTOM_PLAYLISTS_KEY, [], [
            'dafhi.customPlaylists.v1',
            'dopamine.customPlaylists.v1',
        ]),
    );
    isLoadingLibrary = $state(false);
    isIndexing = $state(false);
    statusMessage = $state<string | null>(null);
    errorMessage = $state<string | null>(null);
    // Bumped when a track's love/rating/playCount is mutated in place, so components
    // can re-read it without rebuilding the library array (which invalidates every sort).
    metaVersion = $state(0);
    libraryBusy = $derived(this.isLoadingLibrary || this.isIndexing);

    // Playback
    playback = new ReactivePlaybackState();
    private preMuteVolume = 0.75;
    // Ambient mode: one tap drops to a quiet, non-distracting level; tap again restores.
    ambientMode = $state(false);
    // Near-muted but audible: background music for calls, classes or late nights.
    // The level the user picks in the ambient popover, clamped to the safe band.
    private get ambientTarget(): number {
        const value = this.settings.ambientVolume;
        return typeof value === 'number' && Number.isFinite(value)
            ? Math.max(0.01, Math.min(0.3, value))
            : 0.05;
    }
    private ambientRestoreVolume = 0.75;
    private ambientRaf = 0;
    private ambientTick = false;
    private lastAmbientVolume = -1;
    // Live volume ticks coalesce into one engine call per frame; a commit flushes at once.
    private volumeRaf = 0;
    private pendingVolume: number | null = null;
    private originalQueue: Track[] = [];
    private pollTimer: ReturnType<typeof setInterval> | null = null;
    private pollIntervalMs = 0;
    private pollInFlight = false;
    private artistImageSaveTimer: ReturnType<typeof setTimeout> | null = null;
    private autoIndexTimer: ReturnType<typeof setTimeout> | null = null;
    private lastTickMs = 0;
    private lastDiscordSyncMs = 0;
    // Human label for where playback started ("Álbum · X", "Lista · Y"), shown in Discord.
    private discordSource: string | null = null;
    private advancingTrack = false;
    // Bumped on every track start so backend replies requested earlier can't overwrite the new track.
    private playEpoch = 0;
    // Unplayable tracks skipped in a row; capped at queue length so a fully broken queue can't loop.
    private consecutiveFailures = 0;
    private playRecordedForTrackId: number | null = null;
    private unlistenMediaControl: UnlistenFn | null = null;
    private unlistenPlaybackStateChanged: UnlistenFn | null = null;
    private unlistenUpdateProgress: UnlistenFn | null = null;
    private unlistenSyncProgress: UnlistenFn | null = null;
    private unlistenSyncControl: UnlistenFn | null = null;
    private unlistenOpenAudioFiles: UnlistenFn | null = null;
    private unlistenFloatingClosed: UnlistenFn | null = null;
    private updateCheckTimer: ReturnType<typeof setTimeout> | null = null;
    private listenerCleanups: (() => void)[] = [];

    // Updater
    updateInfo = $state.raw<UpdateInfo | null>(null);
    checkingUpdates = $state(false);
    installingUpdate = $state(false);
    updateProgress = $state<UpdateProgress | null>(null);
    updateError = $state<string | null>(null);

    // LAN Sync
    syncServer = $state<SyncServerInfo>({ ...EMPTY_SYNC_SERVER });
    savedSyncPairing = $state<SyncPairing | null>(null);
    private syncPairingLoaded = false;
    syncProgress = $state<SyncProgress>({
        running: false,
        stage: 'idle',
        completedFiles: 0,
        totalFiles: 0,
        bytesTransferred: 0,
        bytesPerSec: 0,
        currentFile: null,
        error: null,
    });
    syncBusy = $state(false);
    syncServerBusy = $state(false);
    syncResult = $state.raw<SyncResult | null>(null);
    syncError = $state<string | null>(null);
    syncServerError = $state<string | null>(null);
    discoveredSyncServers = $state.raw<DiscoveredSyncServer[]>([]);
    discoveringSyncServers = $state(false);
    private restorePositionMs = 0;
    private restoreTrackPath: string | null = null;
    private lastSessionSaveMs = 0;
    // A rescan requested while one is already running runs once the current scan finishes.
    private pendingRescan = false;
    // Folded "title album file artists genres" per track, built once when the library loads.
    private trackSearchText = new Map<number, string>();

    // Sleep Timer
    sleepTimerMode = $state<SleepTimerMode>('off');
    sleepTimerRemainingSec = $state(0);
    private sleepTimerInterval: ReturnType<typeof setInterval> | null = null;
    // Wall-clock deadline: timer ticks are throttled while the WebView is hidden.
    private sleepTimerEndsAtMs = 0;

    // Settings & Theme
    settings = $state<AppSettings>({
        ...DEFAULT_SETTINGS,
        equalizer: { ...DEFAULT_EQ, bands: [...DEFAULT_EQ.bands] },
    });
    /** True once init() has resolved the persisted settings (not just the defaults). */
    settingsReady = $state(false);
    themePresetId = $state<ThemePresetId>(loadInitialThemePreset());
    nowPlayingBackdrop = $state<NowPlayingBackdropMode>(
        loadStoredJson<NowPlayingBackdropMode>(BACKDROP_MODE_KEY, 'blurred', [
            'dafhi.backdropMode.v1',
            'dopamine.backdropMode.v1',
        ]),
    );
    coverStyle = $state<CoverStyle>(
        loadStoredJson<CoverStyle>(COVER_STYLE_KEY, 'rounded', [
            'dafhi.coverStyle.v1',
            'dopamine.coverStyle.v1',
        ]),
    );
    synesthesiaTuning = $state<SynesthesiaTuning>(loadStoredTuning());
    synesthesiaProfiles = $state<SynesthesiaProfile[]>(loadStoredProfiles());
    searchOpen = $state(false);
    dynamicAccentColor = $state<string | null>(null);
    /** Whole cover palette; drives the logo's per-part colours. */
    dynamicAccentPalette = $state<AccentPalette | null>(null);
    // Bumped when an off-playback accent extraction lands, so views that preview
    // another cover's palette recompute.
    accentRevision = $state(0);
    // While browsing an album, its hue tints the shell wash; the GPU bloom and
    // every playback control keep following the music.
    ambientAccentOverride = $state<string | null>(null);
    systemPrefersDark = $state(
        typeof window !== 'undefined' && window.matchMedia
            ? window.matchMedia('(prefers-color-scheme: dark)').matches
            : true,
    );

    // Now Playing Data
    lyrics = $state<LyricsResult | null>(null);
    lyricsLoading = $state(false);
    lyricsAligningPath = $state<string | null>(null);
    lyricsAlignCancelling = $state(false);
    lyricsAlignError = $state<string | null>(null);
    /** Coarse stage shown while the local model works; there is no real progress yet. */
    lyricsAnalyzeStage = $state<
        'searching' | 'preparing' | 'listening' | 'aligning' | null
    >(null);
    localAlignStatus = $state<LocalAlignStatus | null>(null);
    syncJob = $state<SyncJob | null>(null);
    artistInfo = $state<ArtistInfo | null>(null);
    artistInfoLoading = $state(false);
    private lyricsCache = new Map<string, LyricsResult>();
    private artistInfoCache = new Map<string, ArtistInfo>();
    // Persisted artist -> image URL so rows paint the real photo on the first frame
    // after a WebView restart, instead of flashing the local cover first.
    private artistImageStore = new Map<string, string>(
        Object.entries(
            loadStoredJson<Record<string, string>>(ARTIST_IMAGES_KEY, {}, ['dafhi.artist-images.v1']),
        ),
    );
    private accentCache = new Map<string, AccentPalette | null>();
    private accentPending = new Set<string>();
    private lastLyricsTrackPath: string | null = null;
    private lastArtistInfoName: string | null = null;
    private lastAccentArtwork: string | null = null;
    // Bumped when a background photo fetch lands so list rows re-read the cache.
    private artistInfoVersion = $state(0);
    private artistPrefetchQueue: string[] = [];
    private artistPrefetchInFlight = new Set<string>();
    private artistPrefetchFailed = new Set<string>();
    private artistPrefetchActive = 0;

    // Derived values
    effectiveTheme = $derived<'dark' | 'light'>(
        this.settings.theme === 'system'
            ? this.systemPrefersDark
                ? 'dark'
                : 'light'
            : this.settings.theme,
    );

    activeAccentColor = $derived<string>(
        this.settings.followAlbumCoverColor
            ? this.playback.currentTrack?.artworkId
                ? (this.dynamicAccentColor ?? this.settings.fallbackAccentColor)
                : this.settings.fallbackAccentColor
            : this.settings.accentColor,
    );

    equalizer = $derived<EqSettings>(this.settings.equalizer ?? DEFAULT_EQ);

    crossfadeSeconds = $derived<number>(this.settings.crossfadeSeconds ?? 0);

    sleepTimerBadge = $derived.by<string | null>(() => {
        if (this.sleepTimerMode === 'off') return null;
        if (this.sleepTimerMode === 'track') return '1 track';
        const mins = Math.floor(this.sleepTimerRemainingSec / 60);
        const secs = this.sleepTimerRemainingSec % 60;
        return `${mins}:${secs < 10 ? '0' : ''}${secs}`;
    });

    libraryStats = $derived.by(() => {
        let totalDurationMs = 0;
        for (const t of this.tracks) {
            totalDurationMs += t.durationMs || 0;
        }
        return {
            trackCount: this.tracks.length,
            albumCount: this.albums.length,
            artistCount: this.artists.length,
            totalHours: Math.round((totalDurationMs / 3_600_000) * 10) / 10,
        };
    });

    filteredAlbums = $derived.by(() => {
        const q = foldSearchText(this.searchQuery.trim());
        if (!q) return this.albums;
        return this.albums.filter(
            (a) =>
                foldSearchText(a.title).includes(q) ||
                a.albumArtists.some((ar) => foldSearchText(ar).includes(q)) ||
                a.artists.some((ar) => foldSearchText(ar).includes(q)) ||
                a.genres.some((g) => foldSearchText(g).includes(q)),
        );
    });

    filteredArtists = $derived.by(() => {
        const q = foldSearchText(this.searchQuery.trim());
        if (!q) return this.artists;
        return this.artists.filter((a) => foldSearchText(a.name).includes(q));
    });

    filteredTracks = $derived.by(() => {
        const q = foldSearchText(this.searchQuery.trim());
        if (!q) return this.tracks;
        return this.tracks.filter((t) => (this.trackSearchText.get(t.id) ?? '').includes(q));
    });

    filteredGenres = $derived.by(() => {
        const q = foldSearchText(this.searchQuery.trim());
        if (!q) return this.genres;
        return this.genres.filter((g) => foldSearchText(g.name).includes(q));
    });

    filteredFolders = $derived.by(() => {
        const q = foldSearchText(this.searchQuery.trim());
        if (!q) return this.folders;
        return this.folders.filter((f) => foldSearchText(f.path).includes(q));
    });

    // O(1) pre-sorted tracks lookup by albumKey for AlbumsView / ArtistsView / GenresView
    tracksByAlbumKey = $derived.by(() => {
        const map = new Map<string, Track[]>();
        for (const t of this.tracks) {
            const list = map.get(t.albumKey);
            if (list) list.push(t);
            else map.set(t.albumKey, [t]);
        }
        for (const list of map.values()) {
            list.sort(
                (a, b) =>
                    a.discNumber - b.discNumber ||
                    a.trackNumber - b.trackNumber ||
                    trackCollator.compare(a.title, b.title),
            );
        }
        return map;
    });

    async init(): Promise<void> {
        // Watch OS color scheme changes
        if (typeof window !== 'undefined' && window.matchMedia) {
            const mq = window.matchMedia('(prefers-color-scheme: dark)');
            const onMediaChange = (e: MediaQueryListEvent) => {
                this.systemPrefersDark = e.matches;
            };
            mq.addEventListener('change', onMediaChange);
            this.listenerCleanups.push(() => mq.removeEventListener('change', onMediaChange));
        }

        const normalizeBloom = (v: unknown): BloomIntensity =>
            v === 'off' || v === 'subtle' || v === 'intense' ? v : 'intense';
        const normalizeBloomStyle = (v: unknown): BloomStyle =>
            v === 'bokeh' || v === 'aurora' ? v : 'bokeh';

        // Load persisted settings (in Tauri, backend DB is authoritative for volume)
        const storedSettings = loadStoredJson<Partial<AppSettings> | null>(
            SETTINGS_STORAGE_KEY,
            null,
            ['dafhi.settings.v1', 'dopamine.settings.v1'],
        );
        // A pre-onboarding localStorage copy has no field; its presence means the app was used,
        // so an update from an older build must not show the first-run tour.
        const inferLegacyOnboarding = (settings: AppSettings): AppSettings => {
            if (storedSettings && !('onboardingVersion' in storedSettings)) {
                settings.onboardingVersion = 1;
            }
            return settings;
        };
        if (isTauriRuntime()) {
            let migratedAccent = false;
            try {
                const backendSettings = await getSettingsCmd();
                const backendVolume = clampVolume(backendSettings.volume, DEFAULT_SETTINGS.volume);
                const merged: AppSettings = inferLegacyOnboarding({
                    ...DEFAULT_SETTINGS,
                    ...backendSettings,
                    ...(storedSettings ?? {}),
                    volume: backendVolume,
                });
                merged.equalizer = normalizeEq(merged.equalizer);
                merged.bloomIntensity = normalizeBloom(merged.bloomIntensity);
                merged.bloomStyle = normalizeBloomStyle(merged.bloomStyle);
                // The backend owns the sync connection state; a stale localStorage copy
                // would otherwise wipe the stable pairing token on the next full save.
                merged.syncEnabled = backendSettings.syncEnabled ?? merged.syncEnabled;
                merged.syncProfile = backendSettings.syncProfile ?? merged.syncProfile;
                merged.syncPort = backendSettings.syncPort ?? merged.syncPort;
                merged.syncToken = backendSettings.syncToken ?? merged.syncToken;
                // The old default cobalt was saved into settings; move those installs to the neutral default.
                if (merged.accentColor.toLowerCase() === '#4883e0') {
                    merged.accentColor = DEFAULT_SETTINGS.accentColor;
                    migratedAccent = true;
                }
                this.settings = merged;
                saveStoredJson(SETTINGS_STORAGE_KEY, merged);
                if (storedSettings || migratedAccent) {
                    await updateSettingsCmd(merged);
                }
            } catch {
                const fallbackVolume = clampVolume(storedSettings?.volume, DEFAULT_SETTINGS.volume);
                const fallbackAccent =
                    storedSettings?.accentColor?.toLowerCase() === '#4883e0'
                        ? DEFAULT_SETTINGS.accentColor
                        : (storedSettings?.accentColor ?? DEFAULT_SETTINGS.accentColor);
                this.settings = inferLegacyOnboarding({
                    ...DEFAULT_SETTINGS,
                    ...(storedSettings ?? {}),
                    accentColor: fallbackAccent,
                    volume: fallbackVolume,
                    equalizer: normalizeEq(storedSettings?.equalizer),
                    bloomIntensity: normalizeBloom(storedSettings?.bloomIntensity),
                    bloomStyle: normalizeBloomStyle(storedSettings?.bloomStyle),
                });
            }
            try {
                const livePlayback = await getPlaybackStateCmd();
                const liveVolume = clampVolume(livePlayback.volume, this.settings.volume);
                this.settings = { ...this.settings, volume: liveVolume };
                this.playback.volume = liveVolume;
                this.playback.isMuted = livePlayback.isMuted || liveVolume === 0;
            } catch {
                const v = clampVolume(this.settings.volume, DEFAULT_SETTINGS.volume);
                this.playback.volume = v;
                this.playback.isMuted = v === 0;
            }
        } else {
            const localVolume = clampVolume(storedSettings?.volume, DEFAULT_SETTINGS.volume);
            const localAccent =
                storedSettings?.accentColor?.toLowerCase() === '#4883e0'
                    ? DEFAULT_SETTINGS.accentColor
                    : (storedSettings?.accentColor ?? DEFAULT_SETTINGS.accentColor);
            this.settings = inferLegacyOnboarding({
                ...DEFAULT_SETTINGS,
                ...(storedSettings ?? {}),
                accentColor: localAccent,
                volume: localVolume,
                equalizer: normalizeEq(storedSettings?.equalizer),
                bloomIntensity: normalizeBloom(storedSettings?.bloomIntensity),
                bloomStyle: normalizeBloomStyle(storedSettings?.bloomStyle),
            });
            saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
            this.playback.volume = localVolume;
            this.playback.isMuted = localVolume === 0;
        }

        this.settingsReady = true;
        this.preMuteVolume = this.playback.volume > 0 ? this.playback.volume : DEFAULT_SETTINGS.volume;
        // Show the idle presence ("Explorando la biblioteca") when enabled and nothing was restored.
        void this.syncDiscordPresence(true);

        // Sync EQ & crossfade with backend if running in Tauri
        if (isTauriRuntime()) {
            try {
                const backendEq = normalizeEq(await getEqualizerCmd());
                if (!storedSettings?.equalizer) {
                    this.settings = { ...this.settings, equalizer: backendEq };
                }
            } catch {
                // Backend may not have EQ state yet; ignore gracefully
            }
            try {
                this.unlistenMediaControl?.();
                this.unlistenMediaControl = await listen<string>('media-control-action', (event) => {
                    void this.handleMediaControlAction(event.payload);
                });
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenSyncControl?.();
                this.unlistenSyncControl = await listen<SyncControlEvent>('sync-control', (event) => {
                    void this.handleSyncControlEvent(event.payload);
                });
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenPlaybackStateChanged?.();
                this.unlistenPlaybackStateChanged = await listen('playback-state-changed', () => {
                    void this.resyncAfterBackground();
                });
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenUpdateProgress?.();
                this.unlistenUpdateProgress = await listen<UpdateProgress>(
                    'update-download-progress',
                    (event) => {
                        this.updateProgress = event.payload;
                    },
                );
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenSyncProgress?.();
                this.unlistenSyncProgress = await listen<SyncProgress>(
                    'sync-progress',
                    (event) => {
                        const wasBusy = this.syncBusy;
                        this.syncProgress = event.payload;
                        if (event.payload.running) return;
                        this.syncBusy = false;
                        // Android auto-resume runs without a command promise, so this
                        // listener owns the finish: refresh the library and pairing.
                        void this.loadSyncPairing(true);
                        if (!wasBusy && event.payload.stage === 'done') {
                            this.showToast('Sincronización en segundo plano completada');
                            void this.loadLibrary().then(() => {
                                this.metaVersion++;
                            });
                        }
                    },
                );
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenOpenAudioFiles?.();
                this.unlistenOpenAudioFiles = await listen('open-audio-files', () => {
                    void this.consumeOpenedAudioFiles();
                });
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            try {
                this.unlistenFloatingClosed?.();
                this.unlistenFloatingClosed = await listen('floating-player-closed', () => {
                    void this.handleFloatingPlayerClosed();
                });
            } catch {
                // Event listener unavailable in non-Tauri / restricted environments
            }
            if (!isAndroidUA && this.settings.floatingPlayerEnabled) {
                void this.toggleFloatingPlayer(true);
            }
            try {
                this.syncServer = await getLanSyncStatusCmd();
            } catch {
                // Sync status unavailable; keep default stopped state
            }
            // The phone remote lives wherever the stored pairing does.
            void this.loadSyncPairing();
        }

        await this.loadLibrary();
        void this.refreshLocalAlignStatus();
        this.scheduleAutoIndex();
        if (isTauriRuntime() && this.settings.autoCheckUpdates !== false) {
            this.updateCheckTimer = setTimeout(() => {
                this.updateCheckTimer = null;
                void this.checkForUpdates(true);
            }, 3000);
        }
        this.restorePlaybackSession();
        // Android can recreate the WebView while the engine keeps playing: adopt the live
        // state instead of the saved session, or the next Play restarts the song.
        await this.resyncAfterBackground();
        await this.consumeOpenedAudioFiles();

        // Android WebView can be killed without any unload hook; flush while hidden too.
        if (typeof window !== 'undefined') {
            const onPageHide = () => this.savePlaybackSession();
            const onVisibilityChange = () => {
                setAudioMeterEnabledCmd(document.visibilityState !== 'hidden').catch(() => {});
                if (document.visibilityState === 'hidden') {
                    this.savePlaybackSession();
                    this.stopPolling();
                } else {
                    void this.resyncAfterBackground();
                    // Retry auto-scan if permission prompt delayed initial startup scan
                    if (
                        isTauriRuntime() &&
                        this.tracks.length === 0 &&
                        this.folders.length > 0 &&
                        !this.isIndexing &&
                        !this.isLoadingLibrary
                    ) {
                        void this.reindexLibrary();
                    }
                }
            };
            window.addEventListener('pagehide', onPageHide);
            document.addEventListener('visibilitychange', onVisibilityChange);
            this.listenerCleanups.push(
                () => window.removeEventListener('pagehide', onPageHide),
                () => document.removeEventListener('visibilitychange', onVisibilityChange),
            );
        }
    }

    // --- Playback session persistence (Musicolet-style) ---

    private savePlaybackSession(): void {
        const { queue, queueIndex, currentTrack, isShuffled, loopMode } = this.playback;
        if (!currentTrack) return;
        // Prefer the pending restore offset: after a restore the backend may briefly
        // report position 0 while the UI already shows the saved spot.
        const positionMs = this.restorePositionMs > 0 ? this.restorePositionMs : this.playback.positionMs;
        // Window around the current item: a plain slice would drop the playing track.
        const storedQueue = queueWindow(queue, queueIndex ?? 0);
        const session: StoredPlaybackSession = {
            queuePaths: storedQueue.items.map((t) => t.path),
            originalPaths: this.originalQueue.slice(0, MAX_STORED_QUEUE).map((t) => t.path),
            queueIndex: storedQueue.index,
            trackPath: currentTrack.path,
            isShuffled,
            loopMode,
            positionMs: Math.round(positionMs),
        };
        saveStoredJson(PLAYBACK_SESSION_KEY, session);
        this.savePlaybackPosition();
    }

    /// Persists only the playing clock. The queue snapshot above is rewritten on track
    /// and queue changes, so the periodic tick stays cheap with thousands of tracks.
    private savePlaybackPosition(): void {
        const track = this.playback.currentTrack;
        if (!track) return;
        const positionMs =
            this.restorePositionMs > 0 ? this.restorePositionMs : this.playback.positionMs;
        saveStoredJson(PLAYBACK_POSITION_KEY, {
            trackPath: track.path,
            positionMs: Math.round(positionMs),
        } satisfies StoredPlaybackPosition);
    }

    private maybeSavePlaybackSession(): void {
        const now = performance.now();
        if (now - this.lastSessionSaveMs < 10000) return;
        this.lastSessionSaveMs = now;
        this.savePlaybackPosition();
    }

    private restorePlaybackSession(): void {
        const stored = loadStoredJson<StoredPlaybackSession | null>(PLAYBACK_SESSION_KEY, null, [
            'dafhi.playbackSession.v1',
            LEGACY_PLAYBACK_SESSION_KEY,
        ]);
        if (!stored || !stored.trackPath) return;

        // The queue snapshot is written on track changes; the companion clock is newer.
        const clock = loadStoredJson<StoredPlaybackPosition | null>(PLAYBACK_POSITION_KEY, null);
        if (clock?.trackPath === stored.trackPath) {
            stored.positionMs = clock.positionMs;
        }

        const byPath = new Map(this.tracks.map((t) => [this.normalizeTrackPath(t.path), t]));
        const resolve = (paths: string[]) =>
            paths
                .map((p) => byPath.get(this.normalizeTrackPath(p)))
                .filter((t): t is Track => Boolean(t));

        const currentPathNorm = this.normalizeTrackPath(stored.trackPath);
        const queue = resolve(stored.queuePaths);
        const current = byPath.get(currentPathNorm);
        if (!current) return;
        if (queue.length === 0) queue.push(current);

        this.playback.queue = queue;
        const matchIdx = queue.findIndex(
            (t) => this.normalizeTrackPath(t.path) === currentPathNorm,
        );
        this.playback.queueIndex = restoredQueueIndex(queue.length, matchIdx, stored.queueIndex);
        this.originalQueue = resolve(stored.originalPaths);
        this.playback.isShuffled = stored.isShuffled;
        this.playback.loopMode = stored.loopMode;
        this.playback.currentTrack = current;
        this.playback.durationMs = current.durationMs;
        this.playback.isPlaying = false;
        this.playback.isPaused = true;

        // Restored paused: the backend has nothing loaded, so remember the offset and
        // apply it once the user presses play.
        const maxPos = current.durationMs > 0 ? current.durationMs - 1000 : 0;
        this.restorePositionMs = Math.max(0, Math.min(stored.positionMs, maxPos));
        this.restoreTrackPath = current.path;
        this.playback.positionMs = this.restorePositionMs;
        // Publish the paused session to OS media controls; otherwise media keys
        // stay unrouted until the user starts a track from the UI.
        void setRestoredTrackCmd(current, this.restorePositionMs).catch(() => {});
        void this.refreshAccentColor(current.artworkId);
    }

    // Back from the background (another app took audio focus, then gave it back):
    // the native side may have paused/resumed/finished while JS was suspended, so pull the truth.
    private async resyncAfterBackground(): Promise<void> {
        if (!isTauriRuntime()) return;
        try {
            const epoch = this.playEpoch;
            const wasPlaying = this.playback.isPlaying && !this.playback.isPaused;
            const state = await getPlaybackStateCmd();
            if (epoch !== this.playEpoch) return;
            if (!state.currentTrack) return; // engine idle: keep the restored session as is
            this.restorePositionMs = 0; // engine has a track loaded, so resume it rather than reload
            this.restoreTrackPath = null;
            this.mergeBackendPlaybackState(state, epoch);
            // Stop also reports not-playing and not-paused, but leaves position at 0;
            // only a natural EOF reaches the end of the track.
            const atNaturalEnd = state.durationMs > 0 && state.positionMs >= state.durationMs;

            if (
                wasPlaying &&
                !state.isPlaying &&
                !state.isPaused &&
                atNaturalEnd &&
                !this.advancingTrack &&
                this.playback.currentTrack
            ) {
                this.advancingTrack = true;
                try {
                    await this.nextTrack();
                } finally {
                    this.advancingTrack = false;
                }
                return;
            }

            if (
                state.isPlaying &&
                !state.isPaused &&
                (typeof document === 'undefined' || document.visibilityState !== 'hidden')
            ) {
                this.ensurePolling();
            } else {
                this.stopPolling();
            }
            this.savePlaybackSession();
        } catch {
            // Backend unavailable; the next poll or user action resyncs.
        }
    }

    private async handleMediaControlAction(action: string): Promise<void> {
        switch (action) {
            // Desktop OS media keys and tray: the frontend runs the command itself.
            case 'ui-toggle':
                await this.togglePlayPause();
                break;
            case 'ui-play':
                if (!this.playback.isPlaying || this.playback.isPaused) await this.togglePlayPause();
                break;
            case 'ui-pause':
                if (this.playback.isPlaying && !this.playback.isPaused) await this.togglePlayPause();
                break;
            case 'ui-stop':
                await this.stop();
                break;
            case 'next':
                await this.nextTrack(true);
                break;
            case 'previous':
                await this.prevTrack();
                break;
            // Android notification / headset / audio focus: the engine already applied the
            // action before this event is sent, so the frontend only syncs to it.
            case 'native-next': {
                if (!isTauriRuntime()) return;
                const epoch = this.playEpoch;
                const beforeTrack = this.playback.currentTrack;
                const beforePath = beforeTrack?.path ?? null;
                const beforePosMs = this.playback.positionMs;
                const beforeDurationMs = this.playback.durationMs;
                const expectedPreload = preloadIndex(
                    this.playback.queueIndex,
                    this.playback.queue.length,
                    this.playback.loopMode,
                    this.settings.gaplessPlayback,
                    this.crossfadeSeconds,
                    this.sleepTimerMode,
                );
                const state = await getPlaybackStateCmd().catch(() => null);
                if (epoch !== this.playEpoch) return;
                const advanced =
                    state !== null &&
                    didNativeNextAdvance({
                        beforePath,
                        afterPath: state.currentTrack?.path ?? null,
                        beforePosMs,
                        afterPosMs: state.positionMs,
                        afterIsPlaying: state.isPlaying,
                        afterIsPaused: state.isPaused,
                        preloadedIndex: expectedPreload,
                        queueIndex: this.playback.queueIndex,
                    });
                if (!state || !state.currentTrack || !advanced) {
                    await this.nextTrack(true);
                } else {
                    const samePathRestart =
                        beforePath !== null &&
                        this.normalizeTrackPath(state.currentTrack.path) ===
                            this.normalizeTrackPath(beforePath);
                    if (samePathRestart) {
                        const thresholdMs = beforeDurationMs > 0 ? beforeDurationMs * 0.3 : 30_000;
                        if (
                            beforeTrack &&
                            beforeTrack.id > 0 &&
                            this.playRecordedForTrackId !== beforeTrack.id &&
                            beforePosMs < thresholdMs
                        ) {
                            void recordTrackSkipCmd(beforeTrack.id).catch(() => {});
                        }
                        this.playRecordedForTrackId = null;
                        this.mergeBackendPlaybackState(state, epoch, true);
                        this.preloadNextIfNeeded();
                    } else {
                        this.mergeBackendPlaybackState(state, epoch, true);
                    }
                    this.ensurePolling();
                    this.savePlaybackSession();
                }
                break;
            }
            case 'native-previous':
                await this.prevTrack();
                break;
            case 'native-play':
            case 'native-pause':
            case 'native-toggle':
            case 'native-stop': {
                if (!isTauriRuntime()) return;
                if (action === 'native-stop') this.playEpoch += 1;
                try {
                    const epoch = this.playEpoch;
                    const state = await getPlaybackStateCmd();
                    this.mergeBackendPlaybackState(state, epoch);
                    // Only start from scratch when the engine has nothing loaded (restored
                    // session). Restarting whenever it read "not playing" restarted the song
                    // each time Instagram or a notification gave audio focus back.
                    if (
                        (action === 'native-play' || action === 'native-toggle') &&
                        !state.currentTrack &&
                        this.playback.currentTrack
                    ) {
                        await this.startTrackInternal(this.playback.currentTrack);
                        return;
                    }
                    if (state.isPlaying && !state.isPaused) {
                        this.ensurePolling();
                    } else {
                        this.stopPolling();
                    }
                    if (action === 'native-stop') {
                        void clearDiscordPresenceCmd().catch(() => {});
                    } else {
                        void this.syncDiscordPresence(true);
                    }
                } catch {
                    // Ignore sync errors
                }
                break;
            }
        }
    }

    // Transport commands from a paired phone (the PC's LAN server forwards them).
    private async handleSyncControlEvent(event: SyncControlEvent): Promise<void> {
        // The WebView may have been suspended while the engine kept playing.
        await this.resyncAfterBackground();
        switch (event.action) {
            case 'toggle':
                await this.togglePlayPause();
                break;
            case 'play':
                if (!this.playback.isPlaying || this.playback.isPaused) await this.togglePlayPause();
                break;
            case 'pause':
                if (this.playback.isPlaying && !this.playback.isPaused) await this.togglePlayPause();
                break;
            case 'next':
                await this.nextTrack(true);
                break;
            case 'previous':
                await this.prevTrack();
                break;
            case 'seek':
                if (typeof event.positionMs === 'number') await this.seek(event.positionMs);
                break;
            case 'volume':
                if (typeof event.volume === 'number') await this.setVolume(event.volume);
                break;
            case 'play-track': {
                const path = event.path;
                if (!path) return;
                const target = this.normalizeTrackPath(path);
                const track = this.tracks.find(
                    (candidate) => this.normalizeTrackPath(candidate.path) === target,
                );
                if (track) {
                    await this.playTrack(track);
                } else {
                    this.showToast('Esa canción no está en la biblioteca de este PC');
                }
                break;
            }
        }
    }

    applyThemeToDom(): void {
        if (typeof document === 'undefined') return;
        const root = document.documentElement;
        const mode = this.effectiveTheme;
        const preset = getThemePreset(this.themePresetId);
        // Dark is always pure black: grey-on-grey grounds read muddy even on IPS phones.
        const surfaces = mode === 'dark' ? AMOLED_SURFACES : preset.light;
        // Following the cover is dynamic even before its accent resolves (or when
        // it has none): the neutral guardrails must apply either way.
        const isDynamic = this.settings.followAlbumCoverColor;

        root.dataset.theme = mode;
        root.dataset.preset = preset.id;
        root.dataset.coverStyle = this.coverStyle;

        // Apply preset neutral surface & ink hierarchy
        root.style.setProperty('--bg-primary', surfaces.bgPrimary);
        root.style.setProperty('--bg-side-pane', surfaces.bgSidePane);
        root.style.setProperty('--bg-header', surfaces.bgHeader);
        root.style.setProperty('--bg-footer', surfaces.bgFooter);
        root.style.setProperty('--bg-elevated', surfaces.bgElevated);
        root.style.setProperty('--bg-input', surfaces.bgInput);
        root.style.setProperty('--bg-cover', surfaces.bgCover);
        root.style.setProperty('--bg-hover', surfaces.bgHover);
        root.style.setProperty('--bg-active', surfaces.bgActive);
        root.style.setProperty('--text-primary', surfaces.textPrimary);
        // Contrast floor: secondary/muted ink never drops below ~AA on any preset ground.
        root.style.setProperty('--text-secondary', inkFloor(surfaces.textSecondary, mode === 'dark' ? 0.72 : 0.74));
        root.style.setProperty('--text-muted', inkFloor(surfaces.textMuted, mode === 'dark' ? 0.58 : 0.62));
        root.style.setProperty('--border-subtle', surfaces.borderSubtle);
        root.style.setProperty('--border-strong', surfaces.borderStrong);

        // Perceptually calibrate accent & derived interactive tokens in OKLCH
        const tokens = calibrateAccentTokens(this.activeAccentColor, mode, {
            isDynamicCover: isDynamic,
            presetGradient:
                !this.settings.followAlbumCoverColor &&
                this.settings.accentColor.toLowerCase() === preset.accentColor.toLowerCase()
                    ? [preset.primaryColor, preset.secondaryColor]
                    : undefined,
        });

        root.style.setProperty('--accent-color', tokens.accent);
        root.style.setProperty('--accent-color-hover', tokens.accentHover);
        root.style.setProperty('--accent-soft', tokens.accentSoft);
        root.style.setProperty('--accent-color-subtle', tokens.accentSoft);
        root.style.setProperty('--accent-color-muted', tokens.accentMuted);
        root.style.setProperty('--accent-ring', tokens.accentRing);
        root.style.setProperty('--color-on-accent', tokens.onAccent);
        root.style.setProperty('--accent-text', tokens.accentText);
        root.style.setProperty('--accent-gradient-end', tokens.gradientEnd);

        // Logo parts: with two or more distinct cover hues, the two Cs and the
        // centre dot borrow them; without a palette the mark stays monochrome.
        const brandParts = this.settings.followAlbumCoverColor
            ? brandPartColors(this.dynamicAccentPalette, mode)
            : null;
        if (brandParts) {
            root.style.setProperty('--brand-c-outer', brandParts.outer);
            root.style.setProperty('--brand-c-inner', brandParts.inner);
            root.style.setProperty('--brand-dot', brandParts.dot);
        } else {
            root.style.removeProperty('--brand-c-outer');
            root.style.removeProperty('--brand-c-inner');
            root.style.removeProperty('--brand-dot');
        }

        const amb = ambientTokens(this.activeAccentColor, mode);
        // Browsing an album recolors the wash only; the bloom stays the music's.
        const wash = this.ambientAccentOverride
            ? ambientTokens(this.ambientAccentOverride, mode)
            : amb;
        root.style.setProperty('--ambient', wash.ambient);
        root.style.setProperty('--ambient-2', wash.ambient2);
        root.style.setProperty('--ambient-soft', wash.ambientSoft);
        root.style.setProperty('--bloom-low', amb.bloomLow);
        root.style.setProperty('--bloom-mid', amb.bloomMid);
        root.style.setProperty('--bloom-high', amb.bloomHigh);
        root.dataset.lite = this.settings.liteMode ? 'true' : 'false';
        // Canvas widgets cache --accent-color; tell them the vars are written, so they
        // never read a stale accent when their effect runs before this one in a flush.
        window.dispatchEvent(new Event('ciacco:theme-applied'));
    }


    setThemePreset(id: ThemePresetId): void {
        const preset = getThemePreset(id);
        this.themePresetId = preset.id;
        saveStoredJson(THEME_PRESET_STORAGE_KEY, preset.id);
        // An explicit palette is the accent the user wants to see; stop following covers.
        void this.updateSettings({
            accentColor: preset.accentColor,
            followAlbumCoverColor: false,
        });
    }

    setNowPlayingBackdrop(mode: NowPlayingBackdropMode): void {
        this.nowPlayingBackdrop = mode;
        saveStoredJson(BACKDROP_MODE_KEY, mode);
    }

    setCoverStyle(style: CoverStyle): void {
        this.coverStyle = style;
        saveStoredJson(COVER_STYLE_KEY, style);
    }

    showToast(
        message: string,
        action?: { label: string; run: () => void },
        durationMs = 2400,
    ): void {
        this.toastMessage = message;
        this.toastActionLabel = action?.label ?? null;
        this.toastAction = action?.run ?? null;
        if (this.toastTimer) clearTimeout(this.toastTimer);
        this.toastTimer = setTimeout(() => this.dismissToast(), durationMs);
    }

    dismissToast(): void {
        this.toastMessage = null;
        this.toastActionLabel = null;
        this.toastAction = null;
        if (this.toastTimer) {
            clearTimeout(this.toastTimer);
            this.toastTimer = null;
        }
    }

    runToastAction(): void {
        const action = this.toastAction;
        this.dismissToast();
        action?.();
    }

    openTrackContextMenu(e: MouseEvent, track: Track, contextList?: Track[]): void {
        e.preventDefault();
        e.stopPropagation();
        this.contextMenuTrack = track;
        this.contextMenuList = contextList;
        this.contextMenuPos = { x: e.clientX, y: e.clientY };
    }

    closeTrackContextMenu(): void {
        this.contextMenuTrack = null;
        this.contextMenuList = undefined;
        this.contextMenuPos = null;
    }

    async setEqualizer(eq: EqSettings): Promise<void> {
        const normalized = normalizeEq(eq);
        this.settings = { ...this.settings, equalizer: normalized };
        saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
        try {
            await setEqualizerCmd(normalized, true);
        } catch {
            // ignore
        }
    }

    async setCrossfade(seconds: number): Promise<void> {
        const clamped = Math.max(0, Math.min(10, Math.round(seconds)));
        this.settings = { ...this.settings, crossfadeSeconds: clamped };
        saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
        this.preloadNextIfNeeded();
        try {
            await updateSettingsCmd(this.settings);
        } catch {
            // ignore
        }
    }

    setSleepTimer(mode: SleepTimerMode): void {
        if (this.sleepTimerInterval) {
            clearInterval(this.sleepTimerInterval);
            this.sleepTimerInterval = null;
        }
        this.sleepTimerEndsAtMs = 0;
        this.sleepTimerMode = mode;
        if (mode === 'off') {
            this.sleepTimerRemainingSec = 0;
            this.preloadNextIfNeeded();
            this.showToast('Temporizador apagado');
            return;
        }
        if (mode === 'track') {
            this.sleepTimerRemainingSec = 0;
            this.preloadNextIfNeeded();
            this.showToast('Se pausará al terminar esta canción');
            return;
        }
        const minutes = Math.round(Number(mode));
        if (!Number.isFinite(minutes) || minutes < 1) {
            this.sleepTimerMode = 'off';
            this.sleepTimerRemainingSec = 0;
            return;
        }
        this.sleepTimerEndsAtMs = Date.now() + minutes * 60_000;
        this.sleepTimerRemainingSec = minutes * 60;
        this.showToast(`Temporizador: ${minutes} min`);
        this.sleepTimerInterval = setInterval(() => this.refreshSleepTimer(), 1000);
    }

    /** Recomputes from the deadline, so throttled or late ticks only delay the pause. */
    private refreshSleepTimer(): void {
        const remaining = sleepTimerRemainingSec(this.sleepTimerEndsAtMs, Date.now());
        if (remaining > 0) {
            this.sleepTimerRemainingSec = remaining;
            return;
        }
        this.clearSleepTimerSilent();
        if (this.playback.isPlaying && !this.playback.isPaused) {
            void this.togglePlayPause();
        }
        this.showToast('Temporizador terminado, música en pausa');
    }

    private clearSleepTimerSilent(): void {
        if (this.sleepTimerInterval) {
            clearInterval(this.sleepTimerInterval);
            this.sleepTimerInterval = null;
        }
        this.sleepTimerEndsAtMs = 0;
        this.sleepTimerMode = 'off';
        this.sleepTimerRemainingSec = 0;
    }

    async refreshHomeData(): Promise<void> {
        // Home's aggregates are only visible there; don't hit SQLite on every love/play.
        if (this.activeSection !== 'home') return;
        if (isTauriRuntime()) {
            try {
                const [recent, most, loved] = await Promise.all([
                    getRecentlyPlayedCmd(20),
                    getMostPlayedCmd(16),
                    getLovedTracksCmd(),
                ]);
                this.recentlyPlayed = recent;
                this.mostPlayed = most;
                this.lovedTracks = loved;
                return;
            } catch {
                // Fall back to local computation below
            }
        }
        this.recentlyPlayed = [...this.tracks]
            .filter((t) => t.dateLastPlayed > 0)
            .sort((a, b) => b.dateLastPlayed - a.dateLastPlayed)
            .slice(0, 20);
        this.mostPlayed = [...this.tracks]
            .filter((t) => t.playCount > 0)
            .sort((a, b) => b.playCount - a.playCount)
            .slice(0, 16);
        this.lovedTracks = this.tracks.filter((t) => t.love === 1);
    }

    async loadLibrary(): Promise<void> {
        const load = ++this.libraryLoadSeq;
        const playlistDiskVersion = this.playlistDiskVersion;
        this.isLoadingLibrary = true;
        this.errorMessage = null;
        try {
            const snapshot = await getLibrarySnapshot();
            // A newer load or a playlist mutation superseded this snapshot.
            if (load !== this.libraryLoadSeq) return;
            this.folders = snapshot.folders;
            this.tracks = snapshot.tracks;
            this.rebuildTrackSearchIndex();
            this.albums = snapshot.albums;
            this.artists = snapshot.artists;
            this.genres = snapshot.genres;
            this.backendPlaylists = snapshot.playlists;
            await this.syncCustomPlaylists(snapshot.customPlaylists, playlistDiskVersion);
            await this.refreshHomeData();
        } catch (err) {
            this.errorMessage = err instanceof Error ? err.message : String(err);
        } finally {
            if (load === this.libraryLoadSeq) this.isLoadingLibrary = false;
        }
    }

    private rebuildTrackSearchIndex(): void {
        const index = new Map<number, string>();
        for (const t of this.tracks) {
            index.set(
                t.id,
                foldText(
                    `${t.title} ${t.albumTitle} ${t.fileName} ${t.artists.join(' ')} ${t.genres.join(' ')}`,
                ),
            );
        }
        this.trackSearchText = index;
    }

    private async syncCustomPlaylists(
        fromDisk: CustomPlaylist[],
        diskVersion: number,
    ): Promise<void> {
        if (!isTauriRuntime()) {
            if (this.tracks.length > 0) this.migrateLegacyCustomPlaylistIds();
            return;
        }
        // The snapshot was read before any mutation that landed while it was in flight.
        if (diskVersion === this.playlistDiskVersion) {
            this.customPlaylists = fromDisk;
        }
        await this.migrateCustomPlaylistsToDisk();
    }

    // Older builds stored volatile TrackIDs, which a rescan can renumber. Resolve them to
    // stable paths now that the library is loaded, dropping only files that are really gone.
    private migrateLegacyCustomPlaylistIds(): void {
        if (!this.customPlaylists.some((p) => !Array.isArray(p.trackPaths))) return;
        this.customPlaylists = this.customPlaylists.map((p) => {
            if (Array.isArray(p.trackPaths)) return p;
            return { ...p, trackPaths: this.resolveLegacyTrackIds(p) };
        });
        saveStoredJson(CUSTOM_PLAYLISTS_KEY, this.customPlaylists);
    }

    // One-time move from localStorage to `.m3u8` files. The key shrinks after each list
    // lands, so an interrupted migration retries only what is missing.
    private async migrateCustomPlaylistsToDisk(): Promise<void> {
        const legacy = loadStoredJson<CustomPlaylist[]>(CUSTOM_PLAYLISTS_KEY, [], [
            'dafhi.customPlaylists.v1',
            'dopamine.customPlaylists.v1',
        ]);
        if (!Array.isArray(legacy) || legacy.length === 0) return;
        // Mirrors the Rust sanitizer so a retry matches the file it already wrote.
        const diskName = (raw: string) => {
            let clean = raw
                .trim()
                .replace(/[<>:"/\\|?*\u0000-\u001F\u007F-\u009F]/g, '-');
            while (clean.endsWith('.') || clean.endsWith(' ')) clean = clean.slice(0, -1);
            clean = clean.trim();
            return /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(clean) ? `_${clean}` : clean;
        };
        let pending = [...legacy];
        const forget = (playlist: CustomPlaylist) => {
            pending = pending.filter((entry) => entry !== playlist);
            if (typeof localStorage === 'undefined') return;
            if (pending.length === 0) {
                localStorage.removeItem(CUSTOM_PLAYLISTS_KEY);
            } else {
                saveStoredJson(CUSTOM_PLAYLISTS_KEY, pending);
            }
        };
        for (const playlist of legacy) {
            const name = typeof playlist?.name === 'string' ? playlist.name.trim() : '';
            if (!name) {
                forget(playlist);
                continue;
            }
            const hasPaths = Array.isArray(playlist.trackPaths);
            // TrackIDs need the library loaded; without it they would all resolve to [].
            if (!hasPaths && this.tracks.length === 0) continue;
            const trackPaths = hasPaths
                ? playlist.trackPaths.filter((path) => typeof path === 'string')
                : this.resolveLegacyTrackIds(playlist);
            const alreadyThere = this.customPlaylists.some(
                (p) =>
                    p.name === diskName(name) &&
                    p.trackPaths.length === trackPaths.length &&
                    p.trackPaths.every((path, i) => path === trackPaths[i]),
            );
            if (alreadyThere) {
                forget(playlist);
                continue;
            }
            this.playlistDiskVersion++;
            try {
                const createdAt =
                    typeof playlist.createdAt === 'number' ? playlist.createdAt : undefined;
                const created = await createPlaylistCmd(name, trackPaths, createdAt);
                // Append: legacy lists predate the disk ones, so newest-first survives.
                this.customPlaylists = [...this.customPlaylists, created];
                forget(playlist);
            } catch {
                // Leave it in the key so the next launch retries this list.
            } finally {
                this.playlistDiskVersion++;
            }
        }
    }

    private resolveLegacyTrackIds(playlist: CustomPlaylist): string[] {
        const legacyIds = (playlist as CustomPlaylist & { trackIds?: number[] }).trackIds ?? [];
        const pathById = new Map(this.tracks.map((t) => [t.id, t.path]));
        return legacyIds
            .map((id) => pathById.get(id))
            .filter((path): path is string => Boolean(path));
    }

    async addMusicFolder(path: string): Promise<Folder | null> {
        const trimmed = path.trim();
        if (!trimmed) return null;
        this.errorMessage = null;
        try {
            const created = await addFolder(trimmed);
            if (this.folders.some((f) => f.id === created.id)) {
                this.folders = this.folders.map((f) => (f.id === created.id ? created : f));
            } else {
                this.folders = [...this.folders, created];
            }
            this.statusMessage = `Carpeta agregada: ${created.path}`;
            await this.reindexLibrary();
            return created;
        } catch (err) {
            this.errorMessage = err instanceof Error ? err.message : String(err);
            return null;
        }
    }

    async removeMusicFolder(folderId: number): Promise<void> {
        if (this.isIndexing) {
            this.showToast('Espera a que termine el escaneo para quitar carpetas');
            return;
        }
        this.errorMessage = null;
        try {
            await removeFolder(folderId);
            this.folders = this.folders.filter((f) => f.id !== folderId);
            await this.loadLibrary();
        } catch (err) {
            this.errorMessage = err instanceof Error ? err.message : String(err);
        }
    }

    // First launch on Android inserts the default folder without indexing; desktop misses
    // files added outside the app. Scan once, idle, and never while a track is playing.
    private scheduleAutoIndex(delayMs = 4000): void {
        if (!isTauriRuntime() || this.folders.length === 0 || this.autoIndexTimer !== null) return;
        this.autoIndexTimer = setTimeout(() => {
            this.autoIndexTimer = null;
            if (this.isIndexing || this.isLoadingLibrary || this.playback.isPlaying) {
                // Something was busy: retry later instead of dropping the first scan.
                this.scheduleAutoIndex(30_000);
                return;
            }
            void this.reindexLibrary();
        }, delayMs);
    }

    async reindexLibrary(): Promise<void> {
        if (this.isIndexing) {
            this.pendingRescan = true;
            return;
        }
        this.isIndexing = true;
        this.errorMessage = null;
        this.statusMessage = 'Escaneando la biblioteca…';
        try {
            const count = await indexLibrary();
            await this.loadLibrary();
            this.statusMessage = `${count} ${count === 1 ? 'canción escaneada' : 'canciones escaneadas'}`;
        } catch (err) {
            this.errorMessage = err instanceof Error ? err.message : String(err);
            this.statusMessage = null;
        } finally {
            this.isIndexing = false;
            if (this.pendingRescan) {
                this.pendingRescan = false;
                void this.reindexLibrary();
            }
        }
    }

    // --- Navigation helpers ---

    /**
     * Swaps the visible screen. Plain Svelte update: the View Transitions API was
     * freezing the WebGL Now Playing page and flashing black in WebView2 — the CSS
     * enter animations (dp-view-enter / dp-np-enter) carry the motion instead.
     */
    private navigate(update: () => void): void {
        update();
    }

    registerViewBack(handler: () => boolean): void {
        this.clearViewBack(handler);
        this.viewBackHandlers.push(handler);
    }

    // Identity check: a view destroyed by the {#key} remount must not clear its successor.
    clearViewBack(handler: () => boolean): void {
        const index = this.viewBackHandlers.lastIndexOf(handler);
        if (index >= 0) this.viewBackHandlers.splice(index, 1);
    }

    runViewBack(): boolean {
        return this.viewBackHandlers[this.viewBackHandlers.length - 1]?.() === true;
    }

    setSection(section: NavSection): void {
        if (section === this.activeSection) return;
        const usesSharedCover = section === 'now-playing' || this.activeSection === 'now-playing';
        const apply = () => {
            this.activeSection = section;
            if (section === 'home') void this.refreshHomeData();
        };
        if (usesSharedCover) {
            this.navigate(apply);
        } else {
            apply();
        }
    }

    openNowPlaying(tab?: NowPlayingTab): void {
        this.navigate(() => {
            if (tab) this.nowPlayingTab = tab;
            this.miniPlayerMode = false;
            this.activeSection = 'now-playing';
        });
    }

    setMiniPlayerMode(enabled: boolean): void {
        if (enabled === this.miniPlayerMode) return;
        this.navigate(() => {
            this.miniPlayerMode = enabled;
        });
    }

    // Mini player transitions carry the cover between the two layouts. Kept here
    // so every entry point (button, Esc) leaves the same flight origin behind.
    enterMiniPlayer(): void {
        const hero = document.querySelector('.hero-cover');
        this.miniCoverOrigin = hero ? hero.getBoundingClientRect() : null;
        this.setMiniPlayerMode(true);
    }

    leaveMiniPlayer(): void {
        const cover = document.querySelector('.mini-cover');
        this.coverFlipOrigin = cover ? cover.getBoundingClientRect() : null;
        this.setMiniPlayerMode(false);
    }

    // --- Floating player (separate always-on-top window, desktop only) ---

    async toggleFloatingPlayer(enabled: boolean): Promise<void> {
        if (!isTauriRuntime() || isAndroidUA) return;
        if (!enabled) {
            if (this.settings.floatingPlayerEnabled) {
                await this.updateSettings({ floatingPlayerEnabled: false });
            }
            try {
                await closeFloatingPlayerCmd();
            } catch {
                // The window may already be closed.
            }
            this.floatingPlayerOpen = false;
            return;
        }
        try {
            await openFloatingPlayerCmd(readFloatingBounds(localStorage));
            this.floatingPlayerOpen = true;
            if (!this.settings.floatingPlayerEnabled) {
                await this.updateSettings({ floatingPlayerEnabled: true });
            }
        } catch {
            this.floatingPlayerOpen = false;
            this.showToast('No se pudo abrir el reproductor flotante');
            if (this.settings.floatingPlayerEnabled) {
                await this.updateSettings({ floatingPlayerEnabled: false });
            }
        }
    }

    private async handleFloatingPlayerClosed(): Promise<void> {
        this.floatingPlayerOpen = false;
        if (this.settings.floatingPlayerEnabled) {
            await this.updateSettings({ floatingPlayerEnabled: false });
        }
    }

    // Ctrl/Cmd+K from the player views: land on the collection and open the search field.
    openLibrarySearch(section: NavSection): void {
        this.navigate(() => {
            this.miniPlayerMode = false;
            this.activeSection = section;
            this.searchOpen = true;
        });
    }

    goToArtist(artistName: string): void {
        if (!artistName) return;
        this.navigate(() => {
            this.selectedArtistName = artistName;
            this.miniPlayerMode = false;
            this.activeSection = 'artists';
        });
    }

    goToAlbum(albumKey: string): void {
        if (!albumKey) return;
        this.navigate(() => {
            this.selectedAlbumKey = albumKey;
            this.miniPlayerMode = false;
            this.activeSection = 'albums';
        });
    }

    // --- Playback & Queue ---

    private trackFromPath(path: string): Track {
        const fileName = path.split(/[\\/]/).pop() ?? path;
        return {
            id: 0,
            path,
            fileName,
            title: fileName.replace(/\.[^.]+$/, ''),
            artists: [],
            albumTitle: '',
            albumArtists: [],
            albumKey: '',
            genres: [],
            trackNumber: 0,
            trackCount: 0,
            discNumber: 0,
            discCount: 0,
            durationMs: 0,
            year: 0,
            bitRate: 0,
            sampleRate: 0,
            fileSize: 0,
            mimeType: '',
            rating: 0,
            love: 0,
            playCount: 0,
            skipCount: 0,
            dateAdded: 0,
            dateLastPlayed: 0,
            hasLyrics: false,
            artworkId: null,
            replayGainTrackGain: null,
            replayGainTrackPeak: null,
            replayGainAlbumGain: null,
            replayGainAlbumPeak: null,
        };
    }

    private async consumeOpenedAudioFiles(): Promise<void> {
        let paths: string[] = [];
        try {
            paths = await takePendingOpenFilesCmd();
        } catch {
            return;
        }
        if (paths.length === 0) return;
        const byPath = new Map(
            this.tracks.map((track) => [this.normalizeTrackPath(track.path), track]),
        );
        const opened = paths.map(
            (path) => byPath.get(this.normalizeTrackPath(path)) ?? this.trackFromPath(path),
        );
        await this.playTracks(opened, 0);
    }

    async playTracks(
        list: Track[],
        startIndex = 0,
        source: string | null = null,
    ): Promise<void> {
        if (list.length === 0) return;
        this.discordSource = source;
        const clamped = Math.max(0, Math.min(startIndex, list.length - 1));
        this.originalQueue = [...list];

        let queue = [...list];
        let queueIndex = clamped;

        if (this.playback.isShuffled) {
            const selected = queue[clamped];
            const rest = queue.filter((_, i) => i !== clamped);
            for (let i = rest.length - 1; i > 0; i--) {
                const j = Math.floor(Math.random() * (i + 1));
                [rest[i], rest[j]] = [rest[j], rest[i]];
            }
            queue = [selected, ...rest];
            queueIndex = 0;
        }

        this.playback.queue = queue;
        this.playback.queueIndex = queueIndex;
        await this.startTrackInternal(queue[queueIndex]);
    }

    async playTrack(track: Track, contextList?: Track[]): Promise<void> {
        const source = contextList && contextList.length > 0 ? contextList : this.tracks.length > 0 ? this.tracks : [track];
        const idx = source.findIndex((t) => t.id === track.id && t.path === track.path);
        if (idx >= 0) {
            await this.playTracks(source, idx);
        } else {
            await this.playTracks([track], 0);
        }
    }

    // One entry point for the "shuffle play" buttons in every view.
    shufflePlay(tracks: Track[], source: string | null = null): void {
        if (tracks.length === 0) return;
        const start = Math.floor(Math.random() * tracks.length);
        if (!this.playback.isShuffled) this.toggleShuffle();
        void this.playTracks(tracks, start, source);
    }

    playAlbum(album: Album, shuffle = false): void {
        const list = this.tracksByAlbumKey.get(album.albumKey) ?? [];
        if (list.length === 0) return;
        if (shuffle && !this.playback.isShuffled) this.toggleShuffle();
        const start = shuffle ? Math.floor(Math.random() * list.length) : 0;
        void this.playTracks(list, start, `Álbum · ${album.title}`);
    }

    async playFromQueue(index: number): Promise<void> {
        if (index < 0 || index >= this.playback.queue.length) return;
        this.playback.queueIndex = index;
        await this.startTrackInternal(this.playback.queue[index]);
    }

    removeFromQueue(index: number): void {
        const result = removeQueueIndex(this.playback.queue, this.playback.queueIndex, index);
        if (!result.changed) return;
        const removed = this.playback.queue[index];
        // Mirror the edit into the unshuffled snapshot so turning shuffle off keeps it.
        // First occurrence only: the queue may hold the same track twice.
        if (this.originalQueue.length > 0) {
            const mirrorIdx = this.originalQueue.findIndex((t) => sameTrack(t, removed));
            if (mirrorIdx >= 0) this.originalQueue.splice(mirrorIdx, 1);
        }
        this.playback.queue = result.queue;
        this.playback.queueIndex = result.queueIndex;
        // Removing the playing track moves on to what took its slot, or stops at the end.
        if (result.removedCurrent) {
            if (result.playIndex !== null) void this.startTrackInternal(result.queue[result.playIndex]);
            else void this.stop();
            return;
        }
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
    }

    playNext(track: Track): void {
        if (this.playback.queue.length === 0 || this.playback.queueIndex === null) {
            void this.playTracks([track], 0);
            return;
        }
        const insertAt = this.playback.queueIndex + 1;
        const nextQueue = [
            ...this.playback.queue.slice(0, insertAt),
            track,
            ...this.playback.queue.slice(insertAt),
        ];
        // Mirror the edit into the unshuffled snapshot, after the same current track.
        if (this.originalQueue.length > 0) {
            const anchor = this.playback.queue[this.playback.queueIndex];
            const anchorIdx = anchor ? this.originalQueue.findIndex((t) => sameTrack(t, anchor)) : -1;
            this.originalQueue =
                anchorIdx >= 0
                    ? [
                          ...this.originalQueue.slice(0, anchorIdx + 1),
                          track,
                          ...this.originalQueue.slice(anchorIdx + 1),
                      ]
                    : [...this.originalQueue, track];
        }
        this.playback.queue = nextQueue;
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
        this.showToast(`Sonará después: ${track.title || track.fileName}`);
    }

    addToQueue(track: Track): void {
        if (this.playback.queue.length === 0) {
            void this.playTracks([track], 0);
            return;
        }
        this.playback.queue = [...this.playback.queue, track];
        // Mirror the edit into the unshuffled snapshot so turning shuffle off keeps it.
        if (this.originalQueue.length > 0) {
            this.originalQueue = [...this.originalQueue, track];
        }
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
        this.showToast(`Agregada a la cola: ${track.title || track.fileName}`);
    }

    moveQueueItem(fromIndex: number, toIndex: number): void {
        const result = moveQueueIndex(
            this.playback.queue,
            this.playback.queueIndex,
            fromIndex,
            toIndex,
        );
        if (!result.changed) return;
        const moved = result.queue[toIndex];

        // Mirror the move into the unshuffled snapshot, next to its new neighbor.
        if (this.originalQueue.length > 0) {
            const without = this.originalQueue.filter((t) => !sameTrack(t, moved));
            const neighbor = toIndex > 0 ? result.queue[toIndex - 1] : undefined;
            const neighborIdx = neighbor ? without.findIndex((t) => sameTrack(t, neighbor)) : -1;
            this.originalQueue =
                neighborIdx >= 0
                    ? [...without.slice(0, neighborIdx + 1), moved, ...without.slice(neighborIdx + 1)]
                    : [moved, ...without];
        }

        this.playback.queue = result.queue;
        this.playback.queueIndex = result.queueIndex;
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
    }

    async saveQueueAsPlaylist(name?: string): Promise<CustomPlaylist | null> {
        if (this.playback.queue.length === 0) return null;
        const label =
            name?.trim() ||
            `Queue ${new Date().toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}`;
        const uniquePaths = [...new Set(this.playback.queue.map((t) => t.path).filter(Boolean))];
        const created = await this.createPlaylistRecord(label, uniquePaths);
        if (created) {
            this.showToast(`Guardada "${created.name}" (${created.trackPaths.length} canciones)`);
        }
        return created;
    }

    clearQueue(): void {
        const current = this.playback.currentTrack;
        if (current) {
            this.playback.queue = [current];
            this.playback.queueIndex = 0;
        } else {
            this.playback.queue = [];
            this.playback.queueIndex = null;
        }
        this.originalQueue = [...this.playback.queue];
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
    }

    private async startTrackInternal(track: Track): Promise<void> {
        // A poll tick in flight while the engine still reports the previous track would
        // merge as a "track changed" event and record the new track as played/skipped.
        this.stopPolling();
        this.playRecordedForTrackId = null;
        // Only the restored track may consume the saved offset; any other track starts at 0.
        const pendingSeek =
            this.restoreTrackPath !== null &&
            this.normalizeTrackPath(this.restoreTrackPath) === this.normalizeTrackPath(track.path)
                ? this.restorePositionMs
                : 0;
        this.restorePositionMs = 0;
        this.restoreTrackPath = null;
        const epoch = ++this.playEpoch;
        this.playback.currentTrack = track;
        this.playback.durationMs = track.durationMs;
        this.playback.positionMs = pendingSeek;
        this.playback.isPlaying = true;
        this.playback.isPaused = false;

        if (isTauriRuntime()) {
            try {
                const state = await playTrackCmd(track);
                if (epoch !== this.playEpoch) return; // a newer track started meanwhile
                this.consecutiveFailures = 0;
                this.mergeBackendPlaybackState(state, epoch);
                if (pendingSeek > 0) {
                    const seeked = await seekPlaybackCmd(pendingSeek);
                    this.mergeBackendPlaybackState(seeked, epoch);
                }
            } catch (err) {
                if (epoch !== this.playEpoch) return;
                this.errorMessage = err instanceof Error ? err.message : String(err);
                this.playback.isPlaying = false;
                this.consecutiveFailures += 1;
                const { queue, queueIndex, loopMode } = this.playback;
                const next =
                    queueIndex === null ? -1
                    : queueIndex + 1 < queue.length ? queueIndex + 1
                    : loopMode === 'all' ? 0
                    : -1;
                if (next >= 0 && this.consecutiveFailures < queue.length) {
                    this.showToast(`No se pudo reproducir "${track.title}", saltando`);
                    this.playback.queueIndex = next;
                    await this.startTrackInternal(queue[next]);
                    return;
                }
                this.consecutiveFailures = 0;
                this.showToast(`No se pudo reproducir "${track.title}"`);
            }
        }

        this.ensurePolling();
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
        void this.refreshTrackSideEffects(track);
        void this.syncDiscordPresence(true);
    }

    private normalizeTrackPath(path: string): string {
        return path.replace(/\\/g, '/').toLowerCase();
    }

    // `epoch` is this.playEpoch when the request was sent; replies from before a newer track start are dropped.
    private mergeBackendPlaybackState(
        state: PlaybackState,
        epoch: number,
        isManualSkip = false,
    ): void {
        if (epoch !== this.playEpoch) return;
        const prevTrack = this.playback.currentTrack;
        const prevPosMs = this.playback.positionMs;
        const prevDurationMs = this.playback.durationMs;

        this.playback.isPlaying = state.isPlaying;
        this.playback.isPaused = state.isPaused;
        this.playback.positionMs = state.positionMs;
        if (state.durationMs > 0) {
            this.playback.durationMs = state.durationMs;
        }
        this.playback.level = Number.isFinite(state.level) ? state.level : 0;
        this.playback.levelLow = Number.isFinite(state.levelLow) ? state.levelLow! : this.playback.level;
        this.playback.levelMid = Number.isFinite(state.levelMid) ? state.levelMid! : this.playback.level;
        this.playback.levelHigh = Number.isFinite(state.levelHigh) ? state.levelHigh! : this.playback.level;
        this.playback.stereoPan = Number.isFinite(state.stereoPan) ? state.stereoPan! : 0;
        this.playback.kickImpulse =
            state.isPlaying && !state.isPaused ? clampNumber(state.kickImpulse, 0, 1, 0) : 0;

        const incoming = state.currentTrack;
        if (!incoming) return;

        const incomingNorm = this.normalizeTrackPath(incoming.path);
        const prevNorm = prevTrack ? this.normalizeTrackPath(prevTrack.path) : null;

        if (prevNorm && prevNorm === incomingNorm) {
            // Same track: keep rich library metadata rather than overwriting with synthetic Track.
            if (prevTrack && prevTrack.id === 0 && incoming.id > 0) {
                this.playback.currentTrack = incoming;
            }
            // If loopMode === 'one' wrapped gaplessly back to the start, re-arm gapless preload.
            if (
                this.playback.loopMode === 'one' &&
                prevDurationMs > 5000 &&
                prevPosMs > prevDurationMs - 2000 &&
                state.positionMs < 1500
            ) {
                this.preloadNextIfNeeded();
                void this.syncDiscordPresence(true);
            }
            return;
        }

        // Backend advanced gaplessly (or changed track externally) to a different path.
        if (isManualSkip) {
            const thresholdMs = prevDurationMs > 0 ? prevDurationMs * 0.3 : 30_000;
            if (
                prevTrack &&
                prevTrack.id > 0 &&
                this.playRecordedForTrackId !== prevTrack.id &&
                prevPosMs < thresholdMs
            ) {
                void recordTrackSkipCmd(prevTrack.id).catch(() => {});
            }
        } else if (prevTrack && prevTrack.id > 0 && this.playRecordedForTrackId !== prevTrack.id) {
            void this.markCurrentTrackPlayed(prevTrack);
        }
        this.playRecordedForTrackId = null;

        const queue = this.playback.queue;
        const matchedIndex = resolveQueueAdvance(
            incoming.path,
            queue.map((t) => t.path),
            this.playback.queueIndex,
            this.playback.loopMode,
        );

        let resolvedTrack: Track = incoming;
        if (matchedIndex >= 0) {
            this.playback.queueIndex = matchedIndex;
            resolvedTrack = queue[matchedIndex];
        } else {
            const libMatch = this.tracks.find(
                (t) => this.normalizeTrackPath(t.path) === incomingNorm,
            );
            if (libMatch) {
                resolvedTrack = libMatch;
            }
        }

        this.playback.currentTrack = resolvedTrack;
        if (state.durationMs > 0) {
            this.playback.durationMs = state.durationMs;
        } else if (resolvedTrack.durationMs > 0) {
            this.playback.durationMs = resolvedTrack.durationMs;
        }

        // Sleep-at-track-end: adopt the incoming track/index before pausing so the UI
        // doesn't stay on the previous song while the engine is already on the next one.
        if (this.sleepTimerMode === 'track') {
            this.clearSleepTimerSilent();
            this.playback.isPlaying = false;
            this.playback.isPaused = true;
            if (isTauriRuntime()) {
                void pausePlaybackCmd().catch(() => {});
            }
            this.stopPolling();
            this.showToast('Temporizador terminado, pausa al final de la canción');
            return;
        }

        this.preloadNextIfNeeded();
        void this.refreshTrackSideEffects(resolvedTrack);
        void this.syncDiscordPresence(true);
    }

    async togglePlayPause(): Promise<void> {
        if (!this.playback.currentTrack) {
            if (this.tracks.length > 0) {
                await this.playTracks(this.tracks, 0);
            }
            return;
        }

        if (this.playback.isPlaying && !this.playback.isPaused) {
            this.playback.isPlaying = false;
            this.playback.isPaused = true;
            if (isTauriRuntime()) {
                try {
                    const epoch = this.playEpoch;
                    const state = await pausePlaybackCmd();
                    this.mergeBackendPlaybackState(state, epoch);
                } catch {
                    // ignore
                }
            }
            this.stopPolling();
            this.savePlaybackSession();
            void this.syncDiscordPresence(true);
        } else {
            // A session restored after app restart has no track loaded in the backend:
            // start it at the saved position instead of a no-op resume.
            if (this.restorePositionMs > 0 && this.playback.currentTrack) {
                await this.startTrackInternal(this.playback.currentTrack);
                return;
            }
            this.playback.isPlaying = true;
            this.playback.isPaused = false;
            if (isTauriRuntime()) {
                try {
                    const epoch = this.playEpoch;
                    const state = await resumePlaybackCmd();
                    // Backend has nothing loaded (e.g. restored session saved at 0:00): start it instead.
                    if (!state.currentTrack && this.playback.currentTrack && epoch === this.playEpoch) {
                        await this.startTrackInternal(this.playback.currentTrack);
                        return;
                    }
                    this.mergeBackendPlaybackState(state, epoch);
                } catch {
                    // fallback to replaying track if backend was stopped
                    if (this.playback.currentTrack) {
                        await this.startTrackInternal(this.playback.currentTrack);
                        return;
                    }
                }
            }
            this.ensurePolling();
            void this.syncDiscordPresence(true);
        }
    }

    async stop(): Promise<void> {
        // Drop in-flight poll/resync replies: a stale "was playing" result would read the
        // stopped engine as a natural end and start the next track.
        this.playEpoch += 1;
        this.playback.isPlaying = false;
        this.playback.isPaused = false;
        this.playback.positionMs = 0;
        this.stopPolling();
        if (isTauriRuntime()) {
            try {
                await stopPlaybackCmd();
            } catch {
                // ignore
            }
            try {
                await clearDiscordPresenceCmd();
            } catch {
                // ignore
            }
        }
    }

    private mutateTrackInPlace(
        track: Track,
        mutate: (t: Track) => void,
        includeQueue = false,
    ): void {
        const seen = new Set<Track>();
        const apply = (t: Track | null | undefined) => {
            if (!t || seen.has(t) || t.id !== track.id) return;
            seen.add(t);
            mutate(t);
        };
        apply(this.tracks.find((t) => t.id === track.id));
        apply(track);
        apply(this.playback.currentTrack);
        if (includeQueue) {
            for (const t of this.playback.queue) apply(t);
        }
        this.metaVersion += 1;
    }

    private async markCurrentTrackPlayed(track: Track, refreshHome = true): Promise<void> {
        if (!track || track.id <= 0 || this.playRecordedForTrackId === track.id) return;
        this.playRecordedForTrackId = track.id;
        const nowSec = Math.floor(Date.now() / 1000);
        this.mutateTrackInPlace(track, (t) => {
            t.playCount = (t.playCount || 0) + 1;
            t.dateLastPlayed = nowSec;
        });
        try {
            await recordTrackPlayCmd(track.id);
        } catch {
            // ignore
        }
        if (refreshHome) void this.refreshHomeData();
    }

    async nextTrack(manual = false): Promise<void> {
        const { queue, queueIndex, loopMode, currentTrack } = this.playback;
        let { positionMs, durationMs } = this.playback;
        if (queue.length === 0 || queueIndex === null) return;

        if (manual && currentTrack && currentTrack.id > 0) {
            // Polling stops while the app is hidden, so the UI position can be minutes
            // stale; ask the engine before deciding between skip and play.
            if (
                this.playRecordedForTrackId !== currentTrack.id &&
                isTauriRuntime() &&
                typeof document !== 'undefined' &&
                document.visibilityState === 'hidden'
            ) {
                try {
                    const live = await getPlaybackProgressCmd();
                    positionMs = live.positionMs;
                    if (live.durationMs > 0) durationMs = live.durationMs;
                } catch {
                    // keep the last known UI position
                }
            }
            const thresholdMs = durationMs > 0 ? durationMs * 0.3 : 30_000;
            if (this.playRecordedForTrackId !== currentTrack.id) {
                if (positionMs < thresholdMs) {
                    void recordTrackSkipCmd(currentTrack.id).catch(() => {});
                } else {
                    void this.markCurrentTrackPlayed(currentTrack);
                }
            }
        } else if (!manual && currentTrack && currentTrack.id > 0) {
            // Natural finish
            void this.markCurrentTrackPlayed(currentTrack);
        }

        const plan = planNext(
            manual,
            this.sleepTimerMode,
            currentTrack?.id ?? 0,
            queueIndex,
            queue.length,
            loopMode,
        );
        if (plan.kind === 'sleep-stop') {
            this.clearSleepTimerSilent();
            await this.stop();
            this.showToast('Temporizador terminado, pausa al final de la canción');
            return;
        }
        if (plan.kind === 'stop') {
            await this.stop();
            return;
        }
        this.playback.queueIndex = plan.index;
        await this.startTrackInternal(queue[plan.index]);
    }

    async prevTrack(): Promise<void> {
        const { queue, queueIndex, positionMs, loopMode } = this.playback;
        if (queue.length === 0 || queueIndex === null) return;

        const plan = planPrev(positionMs, queueIndex, queue.length, loopMode);
        if (plan.kind === 'restart') {
            await this.seek(0);
            return;
        }
        this.playback.queueIndex = plan.index;
        await this.startTrackInternal(queue[plan.index]);
    }

    async seek(positionMs: number): Promise<void> {
        const clamped = Math.max(0, Math.min(positionMs, this.playback.durationMs || positionMs));
        if (this.restorePositionMs > 0) this.restorePositionMs = clamped;
        this.playback.positionMs = clamped;
        this.lastTickMs = performance.now();
        if (isTauriRuntime()) {
            try {
                const epoch = this.playEpoch;
                const state = await seekPlaybackCmd(clamped);
                this.mergeBackendPlaybackState(state, epoch);
            } catch {
                // ignore
            }
        }
        void this.syncDiscordPresence(true);
    }

    // The bits-ui Slider echoes programmatic value changes through onValueChange;
    // ignore the echo of a volume the ambient fade just wrote.
    setVolumeFromSlider(volume: number): void {
        if (this.ambientMode && Math.abs(volume - this.lastAmbientVolume) < 0.006) return;
        this.setVolumeLive(volume);
    }

    // Slider drag: apply to the engine only, no settings write per tick.
    setVolumeLive(volume: number, persist = false): number | null {
        if (!Number.isFinite(volume)) return null;
        // Any manual move (slider, wheel, mute) takes over and leaves ambient mode.
        if (this.ambientMode && !this.ambientTick) {
            this.ambientMode = false;
            cancelAnimationFrame(this.ambientRaf);
        }
        const clamped = Math.max(0, Math.min(1, volume));
        this.playback.volume = clamped;
        this.playback.isMuted = clamped === 0;
        if (clamped > 0) this.preMuteVolume = clamped;
        if (isTauriRuntime()) {
            if (persist) {
                if (this.volumeRaf) {
                    cancelAnimationFrame(this.volumeRaf);
                    this.volumeRaf = 0;
                }
                this.pendingVolume = null;
                setVolumeCmd(clamped, true).catch(() => {});
            } else {
                this.pendingVolume = clamped;
                if (!this.volumeRaf) {
                    this.volumeRaf = requestAnimationFrame(() => {
                        this.volumeRaf = 0;
                        const pending = this.pendingVolume;
                        this.pendingVolume = null;
                        if (pending !== null) setVolumeCmd(pending, false).catch(() => {});
                    });
                }
            }
        }
        return clamped;
    }

    // Slider commit: same as live, plus one persisted settings write.
    async setVolume(volume: number): Promise<void> {
        const clamped = this.setVolumeLive(volume, true);
        if (clamped === null) return;
        this.settings.volume = clamped;
        saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
    }

    async toggleMute(): Promise<void> {
        if (this.playback.isMuted || this.playback.volume === 0) {
            await this.setVolume(this.preMuteVolume > 0 ? this.preMuteVolume : 0.75);
        } else {
            this.preMuteVolume = this.playback.volume;
            await this.setVolume(0);
        }
    }

    toggleAmbientMode(): void {
        if (this.ambientMode) {
            this.ambientMode = false;
            const restore = this.ambientRestoreVolume > 0 ? this.ambientRestoreVolume : 0.75;
            this.fadeVolume(restore);
            this.settings.volume = restore;
            saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
            return;
        }
        const current = this.playback.volume > 0 ? this.playback.volume : this.preMuteVolume;
        this.ambientRestoreVolume = current > 0 ? current : 0.75;
        this.ambientMode = true;
        this.fadeVolume(Math.min(this.ambientTarget, this.ambientRestoreVolume));
    }

    // Settings slider: applies the level now if ambient mode is on, else on next activation.
    setAmbientVolume(volume: number): void {
        const clamped = Math.max(0.01, Math.min(0.3, volume));
        this.settings.ambientVolume = clamped;
        if (this.ambientMode) {
            const target = Math.min(clamped, this.ambientRestoreVolume);
            this.lastAmbientVolume = target;
            this.ambientTick = true;
            this.setVolumeLive(target, true);
            this.ambientTick = false;
            this.settings.volume = target;
        }
        saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);
    }

    private fadeVolume(target: number): void {
        cancelAnimationFrame(this.ambientRaf);
        const start = this.playback.volume;
        const startedAt = performance.now();
        const tick = (now: number) => {
            const t = Math.min(1, (now - startedAt) / 500);
            const eased = 1 - Math.pow(1 - t, 3);
            const next = start + (target - start) * eased;
            this.lastAmbientVolume = next;
            this.ambientTick = true;
            this.setVolumeLive(next);
            this.ambientTick = false;
            if (t < 1) {
                this.ambientRaf = requestAnimationFrame(tick);
                return;
            }
            this.lastAmbientVolume = target;
            this.ambientTick = true;
            void this.setVolume(target);
            this.ambientTick = false;
        };
        this.ambientRaf = requestAnimationFrame(tick);
    }

    toggleShuffle(): void {
        const nextShuffle = !this.playback.isShuffled;
        this.playback.isShuffled = nextShuffle;
        const current = this.playback.currentTrack;

        if (this.playback.queue.length <= 1) return;

        if (nextShuffle) {
            this.originalQueue = [...this.playback.queue];
            const rest = current
                ? this.playback.queue.filter((t) => t.id !== current.id || t.path !== current.path)
                : [...this.playback.queue];
            for (let i = rest.length - 1; i > 0; i--) {
                const j = Math.floor(Math.random() * (i + 1));
                [rest[i], rest[j]] = [rest[j], rest[i]];
            }
            this.playback.queue = current ? [current, ...rest] : rest;
            this.playback.queueIndex = current ? 0 : this.playback.queueIndex;
        } else if (this.originalQueue.length > 0) {
            this.playback.queue = [...this.originalQueue];
            let currentIdx = current
                ? this.playback.queue.findIndex((t) => t.id === current.id && t.path === current.path)
                : -1;
            // If the current track is missing from the snapshot, append it instead of
            // pointing queueIndex at an unrelated track.
            if (current && currentIdx < 0) {
                this.playback.queue = [...this.playback.queue, current];
                currentIdx = this.playback.queue.length - 1;
            }
            this.playback.queueIndex = Math.max(0, currentIdx);
        }
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
    }

    cycleLoopMode(): void {
        const order: LoopMode[] = ['none', 'all', 'one'];
        const nextIdx = (order.indexOf(this.playback.loopMode) + 1) % order.length;
        this.playback.loopMode = order[nextIdx];
        this.preloadNextIfNeeded();
        this.savePlaybackSession();
    }

    private preloadNextIfNeeded(): void {
        if (!isTauriRuntime()) return;
        const { queue, queueIndex, loopMode } = this.playback;
        // Crossfade also needs the next track in the engine; gapless-off must not disarm it.
        const index = preloadIndex(
            queueIndex,
            queue.length,
            loopMode,
            this.settings.gaplessPlayback,
            this.crossfadeSeconds,
            this.sleepTimerMode,
        );
        void preloadNextTrackCmd(index === null ? null : queue[index] ?? null).catch(() => {});
    }

    private desiredPollIntervalMs(): number {
        const immersive = this.activeSection === 'now-playing' || this.miniPlayerMode;
        if (this.settings.liteMode) {
            return immersive ? 100 : 250;
        }
        const bloomOn = (this.settings.bloomIntensity ?? 'intense') !== 'off';
        // Android WebView JNI bridge is heavier than desktop IPC; keep mobile cadence gentle.
        if (isAndroidUA) {
            if (immersive && bloomOn) return 50;
            if (bloomOn) return 120;
            if (immersive) return 80;
            return 250;
        }
        if (immersive && bloomOn) return 16;
        if (bloomOn) return 33;
        if (immersive) return 55;
        return 250;
    }

    private ensurePolling(): void {
        if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
        const targetMs = this.desiredPollIntervalMs();
        if (this.pollTimer !== null && this.pollIntervalMs === targetMs) return;
        if (this.pollTimer !== null) {
            clearInterval(this.pollTimer);
        }
        this.pollIntervalMs = targetMs;
        this.lastTickMs = performance.now();
        // ~60 Hz immersive+bloom, ~30 Hz shell+bloom, ~18 Hz lyrics-only, 4 Hz idle.
        this.pollTimer = setInterval(() => {
            void this.pollPlaybackTick();
        }, targetMs);
    }

    private stopPolling(): void {
        if (this.pollTimer !== null) {
            clearInterval(this.pollTimer);
            this.pollTimer = null;
            this.pollIntervalMs = 0;
        }
        this.pollInFlight = false;
        this.playback.kickImpulse = 0;
    }

    private async pollPlaybackTick(): Promise<void> {
        if (this.pollInFlight) return;
        if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
            this.stopPolling();
            return;
        }
        if (!this.playback.isPlaying || this.playback.isPaused) {
            this.stopPolling();
            return;
        }
        if (this.pollIntervalMs !== this.desiredPollIntervalMs()) {
            this.ensurePolling();
        }

        if (isTauriRuntime()) {
            this.pollInFlight = true;
            try {
                const epoch = this.playEpoch;
                // Light poll: position + level only. The full PlaybackState (with the
                // 29-field Track) is fetched only when the track or play state changes.
                const progress = await getPlaybackProgressCmd();
                if (epoch !== this.playEpoch) return; // stale: issued before a new track started
                const wasPlaying = this.playback.isPlaying;
                const trackChanged =
                    (progress.trackId ?? null) !== (this.playback.currentTrack?.id ?? null);
                const playbackChanged =
                    progress.isPlaying !== this.playback.isPlaying ||
                    progress.isPaused !== this.playback.isPaused;

                this.playback.positionMs =
                    progress.durationMs > 0
                        ? Math.min(progress.positionMs, progress.durationMs)
                        : progress.positionMs;
                if (progress.durationMs > 0) this.playback.durationMs = progress.durationMs;
                this.playback.level = Number.isFinite(progress.level) ? progress.level : 0;
                this.playback.levelLow = Number.isFinite(progress.levelLow)
                    ? progress.levelLow!
                    : this.playback.level;
                this.playback.levelMid = Number.isFinite(progress.levelMid)
                    ? progress.levelMid!
                    : this.playback.level;
                this.playback.levelHigh = Number.isFinite(progress.levelHigh)
                    ? progress.levelHigh!
                    : this.playback.level;
                this.playback.stereoPan = Number.isFinite(progress.stereoPan)
                    ? progress.stereoPan!
                    : 0;
                this.playback.kickImpulse =
                    progress.isPlaying && !progress.isPaused
                        ? clampNumber(progress.kickImpulse, 0, 1, 0)
                        : 0;
                this.playback.isPlaying = progress.isPlaying;
                this.playback.isPaused = progress.isPaused;

                if (trackChanged || playbackChanged) {
                    const state = await getPlaybackStateCmd();
                    if (epoch !== this.playEpoch) return;
                    this.mergeBackendPlaybackState(state, epoch);

                    // Detect natural end-of-track. A user Stop also reports
                    // not-playing/not-paused but resets position to 0.
                    const atNaturalEnd =
                        state.durationMs > 0 && state.positionMs >= state.durationMs;
                    if (
                        wasPlaying &&
                        !state.isPlaying &&
                        !state.isPaused &&
                        atNaturalEnd &&
                        !this.advancingTrack &&
                        this.playback.currentTrack
                    ) {
                        this.advancingTrack = true;
                        try {
                            await this.nextTrack();
                        } finally {
                            this.advancingTrack = false;
                        }
                        return;
                    }
                }
                this.maybeSavePlaybackSession();
            } catch {
                // ignore transient poll errors
            } finally {
                this.pollInFlight = false;
            }
        } else {
            const now = performance.now();
            const delta = now - this.lastTickMs;
            this.lastTickMs = now;
            this.playback.positionMs = Math.min(
                this.playback.durationMs,
                this.playback.positionMs + delta,
            );
            if (
                this.playback.durationMs > 0 &&
                this.playback.positionMs >= this.playback.durationMs &&
                !this.advancingTrack
            ) {
                this.advancingTrack = true;
                try {
                    await this.nextTrack();
                } finally {
                    this.advancingTrack = false;
                }
            }
        }

        // Record track play once playback passes 30% or 30s (whichever is shorter)
        const curTrack = this.playback.currentTrack;
        if (
            curTrack &&
            curTrack.id > 0 &&
            this.playRecordedForTrackId !== curTrack.id &&
            this.playback.durationMs > 0
        ) {
            const playThreshold = Math.min(this.playback.durationMs * 0.3, 30_000);
            if (this.playback.positionMs >= playThreshold) {
                // Home refresh is skipped for poll-recorded plays; metadata is mutated
                // in place and fanned out through metaVersion.
                void this.markCurrentTrackPlayed(curTrack, false);
            }
        }

        void this.syncDiscordPresence(false);
    }

    private async syncDiscordPresence(force: boolean): Promise<void> {
        if (!isTauriRuntime()) return;
        const now = Date.now();
        if (!force && now - this.lastDiscordSyncMs < 10_000) return;
        this.lastDiscordSyncMs = now;
        const t = this.playback.currentTrack;
        void updateTrayCmd(
            t ? t.title || t.fileName : null,
            t ? t.artists.join(', ') : null,
            this.playback.isPlaying && !this.playback.isPaused,
        ).catch(() => {});

        if (!this.settings.enableDiscordRichPresence || !t) {
            try {
                if (this.settings.enableDiscordRichPresence && this.settings.discordIdlePresence) {
                    await updateDiscordPresenceCmd(null, false, 0, null);
                } else {
                    await clearDiscordPresenceCmd();
                }
            } catch (error) {
                console.warn('[Discord] Could not update idle Rich Presence:', error);
            }
            return;
        }

        try {
            await updateDiscordPresenceCmd(
                t,
                this.playback.isPlaying && !this.playback.isPaused,
                this.playback.positionMs,
                this.discordSource,
            );
        } catch (error) {
            console.warn('[Discord] Could not update Rich Presence:', error);
        }
    }

    private async refreshTrackSideEffects(track: Track): Promise<void> {
        // A cache hit returns before the old fetch's finally runs, so reset spinners here.
        this.lyricsLoading = false;
        this.artistInfoLoading = false;

        // 1. Dynamic accent color from album art
        await this.refreshAccentColor(track.artworkId);

        // 2. Lyrics
        void this.fetchLyricsForTrack(track);

        // 3. Artist Info
        const primaryArtist = track.artists[0] ?? track.albumArtists[0] ?? '';
        if (primaryArtist) {
            void this.fetchArtistInfo(primaryArtist);
        } else {
            this.artistInfo = null;
            this.lastArtistInfoName = null;
        }
    }

    private setDynamicAccent(palette: AccentPalette | null): void {
        this.dynamicAccentColor = palette?.accent ?? null;
        this.dynamicAccentPalette = palette;
    }

    async refreshAccentColor(artworkId: string | null): Promise<void> {
        if (!this.settings.followAlbumCoverColor) {
            this.setDynamicAccent(null);
            return;
        }
        if (!artworkId) {
            this.setDynamicAccent(null);
            this.lastAccentArtwork = null;
            return;
        }
        if (this.lastAccentArtwork !== artworkId) {
            // Drop the previous cover's hue immediately; the cached value (which may
            // be null for monochrome art) applies before the async lookup resolves.
            this.lastAccentArtwork = artworkId;
            this.setDynamicAccent(this.accentCache.get(artworkId) ?? null);
        }
        if (this.accentCache.has(artworkId)) {
            this.setDynamicAccent(this.accentCache.get(artworkId) ?? null);
            return;
        }
        try {
            const palette = await extractAccentPaletteCmd(artworkId);
            setCapped(this.accentCache, artworkId, palette, MAX_ACCENT_CACHE);
            if (this.lastAccentArtwork === artworkId) {
                this.setDynamicAccent(palette);
            }
        } catch {
            setCapped(this.accentCache, artworkId, null, MAX_ACCENT_CACHE);
            if (this.lastAccentArtwork === artworkId) {
                this.setDynamicAccent(null);
            }
        }
    }

    /** Cached accent for an artwork path, without triggering a lookup. */
    peekAccent(artworkId: string | null): string | null {
        return artworkId ? (this.accentCache.get(artworkId)?.accent ?? null) : null;
    }

    /** Resolve and cache an artwork accent for views that preview a cover they are not playing. */
    async ensureAccent(artworkId: string): Promise<void> {
        if (this.accentCache.has(artworkId) || this.accentPending.has(artworkId)) return;
        this.accentPending.add(artworkId);
        try {
            const palette = await extractAccentPaletteCmd(artworkId);
            setCapped(this.accentCache, artworkId, palette, MAX_ACCENT_CACHE);
        } catch {
            setCapped(this.accentCache, artworkId, null, MAX_ACCENT_CACHE);
        } finally {
            this.accentPending.delete(artworkId);
            this.accentRevision += 1;
        }
    }

    async fetchLyricsForTrack(track: Track, force = false): Promise<LyricsResult | null> {
        if (!force && this.lastLyricsTrackPath === track.path && this.lyricsCache.has(track.path)) {
            this.lyrics = this.lyricsCache.get(track.path) ?? null;
            return this.lyrics;
        }
        this.lastLyricsTrackPath = track.path;
        this.lyricsAlignError = null;
        if (!force && this.lyricsCache.has(track.path)) {
            this.lyrics = this.lyricsCache.get(track.path) ?? null;
            return this.lyrics;
        }
        if (!isTauriRuntime()) {
            this.lyrics = null;
            return null;
        }
        this.lyricsLoading = true;
        try {
            const result = await getLyricsCmd(
                track,
                this.settings.downloadLyricsOnline,
                this.settings.saveLyricsToLrc,
                force,
            );
            setCapped(this.lyricsCache, track.path, result, MAX_LYRICS_CACHE);
            if (this.lastLyricsTrackPath === track.path) {
                this.lyrics = result;
            }
            return result;
        } catch {
            if (this.lastLyricsTrackPath === track.path) {
                this.lyrics = null;
            }
            return null;
        } finally {
            if (this.lastLyricsTrackPath === track.path) {
                this.lyricsLoading = false;
            }
        }
    }

    private localAlignTasks = new Map<string, Promise<LyricsResult | null>>();

    private runLocalAlignment(
        track: Track,
        referenceText: string,
        referenceLines: LyricsLine[],
        reportError: boolean,
    ): Promise<LyricsResult | null> {
        const existing = this.localAlignTasks.get(track.path);
        if (existing) return existing;

        const task = (async (): Promise<LyricsResult | null> => {
            this.lyricsAligningPath = track.path;
            this.lyricsAnalyzeStage =
                this.localAlignStatus && !this.localAlignStatus.ready
                    ? 'preparing'
                    : referenceText.trim()
                      ? 'aligning'
                      : 'listening';
            if (reportError) this.lyricsAlignError = null;
            try {
                const aligned = await alignLyricsLocalCmd(
                    track,
                    referenceText,
                    referenceLines,
                    this.settings.saveLyricsToLrc,
                    this.settings.localSyncPlan,
                    this.settings.localLyricsRepair,
                );
                setCapped(this.lyricsCache, track.path, aligned, MAX_LYRICS_CACHE);
                if (this.lastLyricsTrackPath === track.path) {
                    this.lyrics = aligned;
                    this.lyricsAlignError = null;
                }
                if (
                    reportError &&
                    this.settings.localSyncPlan === 'auto' &&
                    aligned.usedPlan
                ) {
                    const engine =
                        aligned.usedPlan === 'medium'
                            ? 'Studio'
                            : aligned.usedPlan === 'basic'
                              ? 'Turbo'
                              : 'Lite';
                    this.showToast(`Smart usó ${engine}`);
                }
                return aligned;
            } catch (error) {
                // Keep the fetched/plain lyrics when the model is unavailable or unsure.
                if (reportError && this.lastLyricsTrackPath === track.path) {
                    this.lyricsAlignError = localAlignErrorText(error);
                }
                return null;
            } finally {
                if (this.lyricsAligningPath === track.path) {
                    this.lyricsAligningPath = null;
                    this.lyricsAnalyzeStage = null;
                }
                this.lyricsAlignCancelling = false;
            }
        })();

        this.localAlignTasks.set(track.path, task);
        void task.finally(() => {
            if (this.localAlignTasks.get(track.path) === task) {
                this.localAlignTasks.delete(track.path);
            }
        });
        return task;
    }

    /**
     * Explicit "analyze and sync" action: works whether the current lyrics are
     * plain, line-synced or missing. It only runs when the user asks for it.
     */
    async syncLyricsLocally(
        track: Track,
        force = false,
        regenerate = false,
    ): Promise<LyricsResult | null> {
        this.lyricsAlignError = null;
        this.lyricsAligningPath = track.path;
        this.lyricsAnalyzeStage = 'searching';
        try {
            // Regenerate ignores whatever lyric is loaded (possibly a bad
            // auto-generated one) and writes a new one from the audio.
            let reference = regenerate
                ? null
                : this.lastLyricsTrackPath === track.path
                  ? this.lyrics
                  : null;
            if (!regenerate && (!reference || !reference.text.trim())) {
                reference = await this.fetchLyricsForTrack(track);
            }
            if (regenerate || !reference || !reference.text.trim()) {
                if (this.settings.localSyncPlan !== 'lite') {
                    // No reference: Turbo/Studio transcribe the lyric.
                    const created = await this.runLocalAlignment(track, '', [], true);
                    if (
                        !created &&
                        !this.lyricsAlignError &&
                        this.lastLyricsTrackPath === track.path
                    ) {
                        this.lyricsAlignError =
                            'El modelo local no pudo crear la letra de esta canción.';
                    }
                    return created;
                }
                if (this.lastLyricsTrackPath === track.path) {
                    this.lyricsAlignError = this.settings.downloadLyricsOnline
                        ? 'No encontramos una letra de referencia. Cambia a Turbo o Studio para crearla desde el audio.'
                        : 'No hay letra de referencia. Activa «Descargar letras», añade un .lrc o cambia a Turbo/Studio.';
                }
                return null;
            }
            // A word-timed lyric is normally final, but the user can force a re-run:
            // the saved timing may come from a bad pass or a different recording.
            if (reference.hasWordTiming && !force) return reference;
            this.lyricsAnalyzeStage = 'aligning';
            // A forced re-run must ignore the saved line times: they may be the
            // very thing that is wrong, and the aligner only fills gaps.
            const aligned = await this.runLocalAlignment(
                track,
                reference.text,
                force ? [] : reference.lines,
                true,
            );
            if (
                !aligned &&
                !this.lyricsAlignError &&
                this.lastLyricsTrackPath === track.path
            ) {
                this.lyricsAlignError = 'El modelo local no pudo alinear esta canción.';
            }
            return aligned;
        } finally {
            if (this.lyricsAligningPath === track.path) {
                this.lyricsAligningPath = null;
                this.lyricsAnalyzeStage = null;
            }
            this.lyricsAlignCancelling = false;
        }
    }

    /** Writes the LRC edited in the timing studio; the backend backs up the sidecar first. */
    async saveLyricsTiming(track: Track, lrc: string): Promise<boolean> {
        try {
            const store = await saveLyricsTimingCmd(track, lrc);
            await this.fetchLyricsForTrack(track, true);
            this.showToast(
                store === 'sidecar'
                    ? 'Tiempos guardados en el .lrc'
                    : 'Tiempos guardados en la app',
            );
            return true;
        } catch (error) {
            this.showToast(localAlignErrorText(error), undefined, 5000);
            return false;
        }
    }

    // --- Local sync engine status / library queue ---

    async refreshLocalAlignStatus(): Promise<LocalAlignStatus | null> {
        if (!isTauriRuntime()) return null;
        try {
            this.localAlignStatus = await localAlignStatusCmd(this.settings.localSyncPlan);
            return this.localAlignStatus;
        } catch {
            return this.localAlignStatus;
        }
    }

    async prepareLocalAlignModel(): Promise<LocalAlignStatus | null> {
        if (!isTauriRuntime()) return null;
        try {
            this.localAlignStatus = await prepareLocalAlignCmd(this.settings.localSyncPlan);
            return this.localAlignStatus;
        } catch (error) {
            // Keep the failure visible in the engine card even if the status poll fails.
            const current = this.localAlignStatus;
            this.localAlignStatus = current
                ? { ...current, state: 'error', error: localAlignErrorText(error) }
                : {
                      supported: true,
                      ready: false,
                      state: 'error',
                      downloadedBytes: 0,
                      totalBytes: 0,
                      freeDiskBytes: 0,
                      error: localAlignErrorText(error),
                      gpuName: null,
                      gpuVramBytes: 0,
                      gpuCuda: false,
                      mediumSupported: false,
                      whisperBackend: 'cpu',
                      gpuIntegrated: null,
                      gpuIntegratedSharedBytes: 0,
                      systemRamBytes: 0,
                      whisperModels: [],
                  };
            return this.localAlignStatus;
        }
    }

    async cancelLocalAlignDownload(): Promise<void> {
        if (!isTauriRuntime() || !this.lyricsAligningPath) return;
        this.lyricsAlignCancelling = true;
        try {
            await cancelLocalAlignDownloadCmd();
        } catch {
            // The running download/alignment reports cancellation by itself.
        }
    }

    async removeLocalAlignModel(): Promise<void> {
        if (!isTauriRuntime()) return;
        try {
            this.localAlignStatus = await removeLocalAlignModelCmd();
            this.lyricsAlignError = null;
        } catch (error) {
            this.showToast(localAlignErrorText(error));
            await this.refreshLocalAlignStatus();
        }
    }

    /**
     * Whole-library pass, explicit and cancellable. It runs one song at a time
     * and stops after the current one when cancelled; it never starts on its own.
     */
    async startLibrarySync(): Promise<void> {
        if (!isTauriRuntime() || this.syncJob?.running || this.tracks.length === 0) return;
        const tracks = [...this.tracks];
        this.syncJob = {
            running: true,
            total: tracks.length,
            done: 0,
            failed: 0,
            skipped: 0,
            created: 0,
            current: 'Preparando el motor local…',
            cancelled: false,
        };
        // Mutate the reactive proxy, not the raw snapshot, so the view updates.
        const job = this.syncJob!;
        this.lyricsAlignError = null;

        try {
            if (!this.localAlignStatus?.ready) {
                const prepared = await this.prepareLocalAlignModel();
                if (!prepared?.ready) {
                    this.showToast('No se pudo preparar el motor de letras');
                    return;
                }
            }
            for (const track of tracks) {
                if (this.syncJob !== job || job.cancelled) break;
                job.current = track.title || track.fileName;
                try {
                    const reference = await getLyricsCmd(
                        track,
                        this.settings.downloadLyricsOnline,
                        this.settings.saveLyricsToLrc,
                        false,
                    );
                    if (reference.hasWordTiming) {
                        job.skipped += 1;
                    } else if (!reference.text.trim() && this.settings.localSyncPlan === 'lite') {
                        job.skipped += 1;
                    } else {
                        const aligned = await this.runLocalAlignment(
                            track,
                            reference.text,
                            reference.lines,
                            false,
                        );
                        if (aligned) {
                            if (aligned.createdLyrics) job.created += 1;
                        } else {
                            job.failed += 1;
                        }
                    }
                } catch {
                    job.failed += 1;
                } finally {
                    job.done += 1;
                }
                // Let the view repaint between songs; model runs are synchronous in Rust.
                await new Promise((resolve) => setTimeout(resolve, 0));
            }
        } finally {
            job.running = false;
            job.current = null;
            const summary = job.cancelled
                ? `Análisis detenido: ${job.done}/${job.total} canciones`
                : `Análisis terminado: ${job.done}/${job.total}, ${job.failed} fallos, ${job.skipped} omitidas`;
            this.showToast(summary);
            void this.refreshLocalAlignStatus();
        }
    }

    cancelLibrarySync(): void {
        if (this.syncJob?.running) this.syncJob.cancelled = true;
    }

    async fetchArtistInfo(artistName: string, force = false): Promise<void> {
        const normalized = artistName.trim();
        if (!normalized || !this.settings.downloadArtistInformation) {
            this.artistInfo = null;
            return;
        }
        const key = normalized.toLowerCase();
        if (!force && this.lastArtistInfoName === key && this.artistInfoCache.has(key)) {
            this.artistInfo = this.artistInfoCache.get(key) ?? null;
            return;
        }
        this.lastArtistInfoName = key;
        if (!force && this.artistInfoCache.has(key)) {
            this.artistInfo = this.artistInfoCache.get(key) ?? null;
            return;
        }
        if (!isTauriRuntime()) {
            this.artistInfo = null;
            return;
        }
        this.artistInfoLoading = true;
        try {
            const info = await getArtistInfoCmd(normalized, force ? 0 : this.artistRefreshDays());
            setCapped(this.artistInfoCache, key, info, MAX_ARTIST_INFO_CACHE);
            this.rememberArtistImage(key, info.imagePath || info.imageUrl);
            this.artistInfoVersion += 1;
            if (this.lastArtistInfoName === key) {
                this.artistInfo = info;
            }
        } catch {
            if (this.lastArtistInfoName === key) {
                this.artistInfo = null;
            }
        } finally {
            if (this.lastArtistInfoName === key) {
                this.artistInfoLoading = false;
            }
        }
    }

    /** Days until cached artist info refreshes, from the Settings cadence. */
    private artistRefreshDays(): number {
        switch (this.settings.artistInfoRefresh) {
            case 'daily':
                return 1;
            case 'weekly':
                return 7;
            default:
                return 30;
        }
    }

    // Persists only real sources (local cache path preferred over the remote URL).
    // A lookup with no portrait drops the stored one, so a stale generic avatar
    // does not outlive it; the in-memory miss is retried on the next session.
    private rememberArtistImage(key: string, imageSource: string | undefined): void {
        if (imageSource) {
            this.artistImageStore.set(key, imageSource);
            while (this.artistImageStore.size > MAX_ARTIST_IMAGE_CACHE) {
                const oldest = this.artistImageStore.keys().next().value;
                if (oldest === undefined) break;
                this.artistImageStore.delete(oldest);
            }
        } else if (!this.artistImageStore.delete(key)) {
            return;
        }
        if (this.artistImageSaveTimer) {
            clearTimeout(this.artistImageSaveTimer);
        }
        this.artistImageSaveTimer = setTimeout(() => {
            this.artistImageSaveTimer = null;
            saveStoredJson(ARTIST_IMAGES_KEY, Object.fromEntries(this.artistImageStore));
        }, 1500);
    }

    // Lets a new visit to Artistas retry artists whose photo lookup failed earlier.
    clearArtistPrefetchFailures(): void {
        this.artistPrefetchFailed.clear();
    }

    // Fills the cache for the rows on screen without touching the selected artist panel;
    // two at a time. Each call replaces the pending window, so a fast scroll cannot queue
    // every artist it flew past.
    prefetchArtistPhotos(names: string[]): void {
        if (!this.settings.downloadArtistInformation || !isTauriRuntime()) return;
        for (const queued of this.artistPrefetchQueue) {
            this.artistPrefetchInFlight.delete(queued.toLowerCase());
        }
        this.artistPrefetchQueue.length = 0;
        for (const raw of names) {
            const key = raw.trim().toLowerCase();
            if (
                !key ||
                this.artistInfoCache.has(key) ||
                this.artistPrefetchInFlight.has(key) ||
                this.artistPrefetchFailed.has(key)
            ) {
                continue;
            }
            this.artistPrefetchInFlight.add(key);
            this.artistPrefetchQueue.push(raw.trim());
        }
        this.drainArtistPrefetch();
    }

    private drainArtistPrefetch(): void {
        while (this.artistPrefetchActive < 2 && this.artistPrefetchQueue.length > 0) {
            const name = this.artistPrefetchQueue.shift()!;
            const key = name.toLowerCase();
            this.artistPrefetchActive += 1;
            void getArtistInfoCmd(name, this.artistRefreshDays())
                .then((info) => {
                    setCapped(this.artistInfoCache, key, info, MAX_ARTIST_INFO_CACHE);
                    this.rememberArtistImage(key, info.imagePath || info.imageUrl);
                    this.artistInfoVersion += 1;
                })
                .catch(() => {
                    this.artistPrefetchFailed.add(key);
                })
                .finally(() => {
                    this.artistPrefetchInFlight.delete(key);
                    this.artistPrefetchActive -= 1;
                    this.drainArtistPrefetch();
                });
        }
    }

    // Reads the $state fields unconditionally so $derived callers re-run when a fetch lands,
    // and matches by name so a pending fetch never shows the previous artist's photo.
    artistImage(artistName: string | null): string | null {
        if (!artistName) return null;
        void this.artistInfoVersion;
        const key = artistName.trim().toLowerCase();
        const info = this.artistInfo;
        if (info && info.name.trim().toLowerCase() === key) {
            return resolveArtworkUrl(info.imagePath || info.imageUrl);
        }
        return resolveArtworkUrl(
            this.artistInfoCache.get(key)?.imagePath ||
                this.artistInfoCache.get(key)?.imageUrl ||
                this.artistImageStore.get(key),
        );
    }

    // --- Track metadata actions ---

    // Metadata is mutated in place so the raw library array keeps its identity and the
    // album grouping / view sorts don't recompute on every play or love. These helpers
    // read metaVersion, which makes the calling component re-render after a mutation.
    trackLove(track: Track | null | undefined): number {
        void this.metaVersion;
        return track?.love ?? 0;
    }

    trackRating(track: Track | null | undefined): number {
        void this.metaVersion;
        return track?.rating ?? 0;
    }

    trackPlayCount(track: Track | null | undefined): number {
        void this.metaVersion;
        return track?.playCount ?? 0;
    }

    async toggleTrackLove(track: Track): Promise<void> {
        const source = this.tracks.find((t) => t.id === track.id) ?? track;
        const prevLove = source.love;
        const nextLove = prevLove === 1 ? 0 : 1;
        this.mutateTrackInPlace(track, (t) => {
            t.love = nextLove;
        }, true);
        try {
            await setTrackLove(track.id, nextLove);
        } catch {
            this.mutateTrackInPlace(track, (t) => {
                t.love = prevLove;
            }, true);
            this.showToast('No se pudo actualizar Me gusta');
        }
        void this.refreshHomeData();
    }

    async setTrackRatingValue(track: Track, rating: number): Promise<void> {
        const source = this.tracks.find((t) => t.id === track.id) ?? track;
        const prevRating = source.rating;
        const clamped = Math.max(0, Math.min(10, rating));
        this.mutateTrackInPlace(track, (t) => {
            t.rating = clamped;
        }, true);
        try {
            await setTrackRating(track.id, clamped);
        } catch {
            this.mutateTrackInPlace(track, (t) => {
                t.rating = prevRating;
            }, true);
            this.showToast('No se pudo actualizar la calificación');
        }
    }

    // --- Custom Playlists ---
    // On desktop each list is an editable `.m3u8` file; the web preview keeps the
    // old localStorage behavior so `npm run dev` still works without a backend.

    private playlistWrites = new Map<string, Promise<void>>();
    private renamingPlaylists = new Map<string, Promise<string>>();
    // Bumped on both sides of every disk mutation; loadLibrary drops snapshots that raced one.
    private playlistDiskVersion = 0;
    private libraryLoadSeq = 0;

    // A queued track write would recreate a deleted file or target the old path after a
    // rename, so both mutations wait for that playlist's queue to settle.
    private async waitForPlaylistWrites(id: string): Promise<void> {
        while (this.playlistWrites.has(id)) {
            await this.playlistWrites.get(id)?.catch(() => {});
        }
    }

    private persistCustomPlaylistsLocally(): void {
        saveStoredJson(CUSTOM_PLAYLISTS_KEY, this.customPlaylists);
    }

    private async createPlaylistRecord(
        name: string,
        trackPaths: string[],
    ): Promise<CustomPlaylist | null> {
        const trimmed = name.trim();
        const uniquePaths = [...new Set(trackPaths.filter((path) => path))];
        if (!trimmed) return null;
        if (isTauriRuntime()) {
            this.playlistDiskVersion++;
            try {
                const created = await createPlaylistCmd(trimmed, uniquePaths);
                this.customPlaylists = [created, ...this.customPlaylists];
                this.selectedPlaylistId = created.id;
                return created;
            } catch {
                this.showToast('No se pudo guardar la lista en disco');
                return null;
            } finally {
                this.playlistDiskVersion++;
            }
        }
        const created: CustomPlaylist = {
            id: `pl_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
            name: trimmed,
            trackPaths: uniquePaths,
            createdAt: Date.now(),
        };
        this.customPlaylists = [created, ...this.customPlaylists];
        this.persistCustomPlaylistsLocally();
        this.selectedPlaylistId = created.id;
        return created;
    }

    async createCustomPlaylist(name: string): Promise<CustomPlaylist | null> {
        return this.createPlaylistRecord(name, []);
    }

    /** Creates a custom playlist from resolved library paths (used to import `.m3u` lists). */
    async createCustomPlaylistFromPaths(
        name: string,
        paths: string[],
    ): Promise<CustomPlaylist | null> {
        const uniquePaths = [...new Set(paths.filter((path) => path))];
        if (!name.trim() || uniquePaths.length === 0) return null;
        const created = await this.createPlaylistRecord(name, uniquePaths);
        if (created) {
            this.showToast(
                `Importada "${created.name}" (${created.trackPaths.length} canciones)`,
            );
        }
        return created;
    }

    async deleteCustomPlaylist(id: string): Promise<void> {
        const index = this.customPlaylists.findIndex((p) => p.id === id);
        if (index < 0) return;
        const removed = this.customPlaylists[index];
        this.customPlaylists = this.customPlaylists.filter((p) => p.id !== id);
        if (this.selectedPlaylistId === id) {
            this.selectedPlaylistId = this.customPlaylists[0]?.id ?? null;
        }
        if (!isTauriRuntime()) {
            this.persistCustomPlaylistsLocally();
            return;
        }
        // Queue the deletion like a write so Undo waits for it instead of recreating
        // the file while it still exists, and await any in-flight rename first.
        this.playlistDiskVersion++;
        const pendingRename = this.renamingPlaylists.get(id);
        const pending = this.playlistWrites.get(id);
        this.playlistWrites.delete(id);
        const deletion = (pendingRename ?? Promise.resolve(id))
            .catch(() => id)
            .then(async (targetId) => {
                await (pending ?? Promise.resolve()).catch(() => {});
                await deletePlaylistCmd(targetId);
            });
        this.playlistWrites.set(id, deletion);
        try {
            await deletion;
        } catch {
            let restore = removed;
            try {
                restore = { ...removed, trackPaths: await getPlaylistEntries(id) };
            } catch {
                // Keep the in-memory snapshot when the file cannot be read.
            }
            const lists = [...this.customPlaylists];
            lists.splice(Math.min(index, lists.length), 0, restore);
            this.customPlaylists = lists;
            this.showToast('No se pudo borrar el archivo de la lista');
        } finally {
            if (this.playlistWrites.get(id) === deletion) this.playlistWrites.delete(id);
            this.playlistDiskVersion++;
        }
    }

    async restoreCustomPlaylist(
        playlist: CustomPlaylist,
        index: number,
        select: boolean,
    ): Promise<void> {
        if (this.customPlaylists.some((p) => p.id === playlist.id)) return;
        let restored = playlist;
        if (isTauriRuntime()) {
            this.playlistDiskVersion++;
            try {
                // Undo can fire while the deletion is still in flight.
                await this.waitForPlaylistWrites(playlist.id);
                // A failed deletion re-added the original; it is already restored.
                if (this.customPlaylists.some((p) => p.id === playlist.id)) return;
                restored = await createPlaylistCmd(
                    playlist.name,
                    playlist.trackPaths,
                    playlist.createdAt,
                );
            } catch {
                this.showToast('No se pudo restaurar la lista');
                return;
            } finally {
                this.playlistDiskVersion++;
            }
        }
        if (this.customPlaylists.some((p) => p.id === restored.id)) return;
        const lists = [...this.customPlaylists];
        lists.splice(Math.min(index, lists.length), 0, restored);
        this.customPlaylists = lists;
        if (!isTauriRuntime()) this.persistCustomPlaylistsLocally();
        if (select) this.selectedPlaylistId = restored.id;
    }

    async renameCustomPlaylist(id: string, name: string): Promise<void> {
        const trimmed = name.trim();
        const playlist = this.customPlaylists.find((p) => p.id === id);
        if (!playlist || !trimmed || trimmed === playlist.name) return;
        if (!isTauriRuntime()) {
            this.customPlaylists = this.customPlaylists.map((p) =>
                p.id === id ? { ...p, name: trimmed } : p,
            );
            this.persistCustomPlaylistsLocally();
            return;
        }
        this.playlistDiskVersion++;
        let renamePromise!: Promise<string>;
        renamePromise = (async (): Promise<string> => {
            try {
                await this.waitForPlaylistWrites(id);
                const renamed = await renamePlaylistCmd(id, trimmed);
                this.customPlaylists = this.customPlaylists.map((p) =>
                    p.id === id ? renamed : p,
                );
                if (this.selectedPlaylistId === id) this.selectedPlaylistId = renamed.id;
                return renamed.id;
            } catch {
                this.showToast('No se pudo renombrar la lista');
                return id;
            } finally {
                if (this.renamingPlaylists.get(id) === renamePromise) {
                    this.renamingPlaylists.delete(id);
                }
                this.playlistDiskVersion++;
            }
        })();
        this.renamingPlaylists.set(id, renamePromise);
        await renamePromise;
    }

    async addTrackToCustomPlaylist(playlistId: string, trackId: number): Promise<void> {
        // An edit during a rename would recreate the old file; drop the click.
        if (this.renamingPlaylists.has(playlistId)) return;
        // Callers still pass a TrackID; store the stable path so a rescan cannot orphan it.
        const trackPath = this.tracks.find((t) => t.id === trackId)?.path;
        const playlist = this.customPlaylists.find((p) => p.id === playlistId);
        if (!trackPath || !playlist) return;
        const trackKey = pathKey(trackPath);
        if (playlist.trackPaths.some((path) => pathKey(path) === trackKey)) return;
        const trackPaths = [...playlist.trackPaths, trackPath];
        this.customPlaylists = this.customPlaylists.map((p) =>
            p.id === playlistId ? { ...p, trackPaths } : p,
        );
        await this.persistPlaylistTracks(playlist, trackPaths);
    }

    async removeTrackFromCustomPlaylist(playlistId: string, trackId: number): Promise<void> {
        if (this.renamingPlaylists.has(playlistId)) return;
        const trackPath = this.tracks.find((t) => t.id === trackId)?.path;
        const playlist = this.customPlaylists.find((p) => p.id === playlistId);
        if (!trackPath || !playlist) return;
        const trackKey = pathKey(trackPath);
        const trackPaths = playlist.trackPaths.filter((path) => pathKey(path) !== trackKey);
        if (trackPaths.length === playlist.trackPaths.length) return;
        this.customPlaylists = this.customPlaylists.map((p) =>
            p.id === playlistId ? { ...p, trackPaths } : p,
        );
        await this.persistPlaylistTracks(playlist, trackPaths);
    }

    private persistPlaylistTracks(
        previous: CustomPlaylist,
        trackPaths: string[],
    ): Promise<void> {
        if (!isTauriRuntime()) {
            this.persistCustomPlaylistsLocally();
            return Promise.resolve();
        }
        // Queue writes per playlist so rapid add/remove clicks land in order.
        this.playlistDiskVersion++;
        const id = previous.id;
        const previousWrite = this.playlistWrites.get(id) ?? Promise.resolve();
        let write: Promise<void>;
        write = previousWrite
            .catch(() => {
                // The earlier write already reported its own failure.
            })
            .then(() => setPlaylistTracksCmd(id, trackPaths))
            .catch(async () => {
                // Roll back only when no newer edit is queued behind this write, and
                // prefer the actual file contents over the optimistic snapshot.
                if (this.playlistWrites.get(id) !== write) return;
                try {
                    const persisted = await getPlaylistEntries(id);
                    // A newer edit queued during the read wins over the disk snapshot.
                    if (this.playlistWrites.get(id) !== write) return;
                    this.customPlaylists = this.customPlaylists.map((p) =>
                        p.id === id ? { ...p, trackPaths: persisted } : p,
                    );
                } catch {
                    if (this.playlistWrites.get(id) !== write) return;
                    this.customPlaylists = this.customPlaylists.map((p) =>
                        p.id === id ? previous : p,
                    );
                }
                this.showToast('No se pudo guardar la lista en disco');
            })
            .finally(() => {
                this.playlistDiskVersion++;
                if (this.playlistWrites.get(id) === write) this.playlistWrites.delete(id);
            });
        this.playlistWrites.set(id, write);
        return write;
    }

    // --- Updater ---

    async checkForUpdates(silent = false): Promise<void> {
        if (this.checkingUpdates || this.installingUpdate) return;
        this.checkingUpdates = true;
        if (!silent) this.updateError = null;
        try {
            const info = await checkForUpdatesCmd();
            this.updateInfo = info;
            this.updateError = null;
            if (info.available) {
                if (silent) {
                    this.showToast(
                        `Ciacco v${info.latestVersion} disponible`,
                        { label: 'Ver', run: () => this.setSection('settings') },
                        5000,
                    );
                }
            } else if (!silent) {
                this.showToast('Ya tienes la última versión');
            }
        } catch (err) {
            if (!silent) {
                const msg = err instanceof Error ? err.message : String(err);
                this.updateError = msg || 'No se pudo buscar actualizaciones';
                this.showToast('No se pudo buscar actualizaciones');
            }
        } finally {
            this.checkingUpdates = false;
        }
    }

    async installUpdate(): Promise<void> {
        const info = this.updateInfo;
        if (!info?.available || this.installingUpdate) return;
        if (!info.canAutoInstall) {
            await openExternalUrl(info.releaseUrl);
            return;
        }
        this.installingUpdate = true;
        this.updateError = null;
        this.updateProgress = { downloaded: 0, total: info.assetSize ?? null, percent: 0 };
        try {
            const status = await installUpdateCmd();
            if (/unconfigured|manual|fallback|unavailable/i.test(status)) {
                this.showToast('Instalador automático no configurado; abriendo release');
                await openExternalUrl(info.releaseUrl);
            } else if (status === 'permission-required') {
                this.showToast('Permite instalar aplicaciones desconocidas y reintenta', undefined, 4500);
            } else if (status === 'installer-launched') {
                this.showToast('Abriendo instalador de Android…');
            } else if (status === 'installed') {
                this.showToast('Actualización lista');
            }
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err);
            if (
                /unconfigured|not configured|pubkey|signing|signature|latest\.json|unavailable|unsupported/i.test(
                    msg,
                )
            ) {
                this.updateError = null;
                this.showToast('Instalador automático no disponible; abriendo release');
                await openExternalUrl(info.releaseUrl);
            } else {
                this.updateError = msg || 'No se pudo instalar la actualización';
                this.showToast('No se pudo instalar la actualización');
            }
        } finally {
            this.installingUpdate = false;
            this.updateProgress = null;
        }
    }

    // --- LAN Sync ---

    /// Re-reads the backend server state: auto-start finishes after the initial
    /// status call, so the QR would otherwise stay hidden until a toggle.
    async refreshLanSyncStatus(): Promise<void> {
        try {
            this.syncServer = await getLanSyncStatusCmd();
        } catch {
            // Keep the last known state; the next refresh will retry.
        }
    }

    async toggleLanSyncServer(profile: SyncProfile = this.syncServer.profile): Promise<void> {
        if (this.syncServerBusy) return;
        this.syncServerBusy = true;
        this.syncServerError = null;
        try {
            if (this.syncServer.running) {
                await stopLanSyncServerCmd();
                this.settings.syncEnabled = false;
                this.syncServer = { ...EMPTY_SYNC_SERVER, profile };
                this.showToast('Servidor LAN detenido');
            } else {
                this.syncServer = await startLanSyncServerCmd(profile);
                this.settings.syncEnabled = true;
                this.settings.syncProfile = profile;
                if (this.syncServer.token) this.settings.syncToken = this.syncServer.token;
                if (this.syncServer.port) this.settings.syncPort = this.syncServer.port;
                this.showToast('Servidor LAN activo');
            }
        } catch (err) {
            this.settings.syncEnabled = false;
            const msg = err instanceof Error ? err.message : String(err);
            this.syncServerError = msg || 'No se pudo cambiar el estado del servidor LAN';
            this.showToast(this.syncServerError);
        } finally {
            this.syncServerBusy = false;
        }
    }

    async setLanSyncProfile(profile: SyncProfile): Promise<void> {
        if (this.syncServer.profile === profile) return;
        if (!this.syncServer.running) {
            this.syncServer = { ...this.syncServer, profile };
            void this.updateSettings({ syncProfile: profile });
            return;
        }
        if (this.syncServerBusy) return;
        this.syncServerBusy = true;
        this.syncServerError = null;
        try {
            await stopLanSyncServerCmd();
            this.syncServer = await startLanSyncServerCmd(profile);
            this.settings.syncProfile = profile;
            if (this.syncServer.token) this.settings.syncToken = this.syncServer.token;
            if (this.syncServer.port) this.settings.syncPort = this.syncServer.port;
            this.showToast('Perfil de sincronización actualizado');
        } catch (err) {
            try {
                this.syncServer = await getLanSyncStatusCmd();
            } catch {
                this.syncServer = {
                    ...this.syncServer,
                    running: false,
                    url: null,
                    token: null,
                    qrSvg: null,
                };
            }
            const msg = err instanceof Error ? err.message : String(err);
            this.syncServerError = msg || 'No se pudo actualizar el perfil LAN';
            this.showToast(this.syncServerError);
        } finally {
            this.syncServerBusy = false;
        }
    }

    async discoverLanSyncServers(): Promise<void> {
        if (this.discoveringSyncServers) return;
        this.discoveringSyncServers = true;
        try {
            this.discoveredSyncServers = await discoverLanSyncServersCmd();
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err);
            this.showToast(msg || 'No se pudo buscar PCs en la red');
        } finally {
            this.discoveringSyncServers = false;
        }
    }

    async startLanSyncClient(
        pairingUrl: string,
        token?: string | null,
        targetDir?: string | null,
    ): Promise<void> {
        const cleanUrl = pairingUrl.trim();
        if (!cleanUrl) {
            this.syncError = 'Ingresa la URL de emparejamiento o código QR';
            return;
        }
        if (this.syncBusy || this.syncProgress.running) return;
        const cleanToken = token?.trim() ? token.trim() : null;
        this.syncBusy = true;
        this.syncResult = null;
        this.syncError = null;
        this.syncProgress = {
            running: true,
            stage: 'connecting',
            completedFiles: 0,
            totalFiles: 0,
            bytesTransferred: 0,
            bytesPerSec: 0,
            currentFile: null,
            error: null,
        };
        try {
            const result = await startLanSyncClientCmd(cleanUrl, cleanToken, targetDir ?? null);
            this.syncResult = result;
            try {
                this.savedSyncPairing = await saveSyncPairingCmd(cleanUrl, cleanToken);
            } catch {
                // The sync succeeded; remembering the pairing is best-effort.
            }
            this.syncProgress = {
                ...this.syncProgress,
                running: false,
                stage: 'done',
                currentFile: null,
                error: null,
            };
            await this.loadLibrary();
            this.metaVersion++;
            this.showToast(
                `Sincronización completa: ${result.copied} copiados, ${result.playlistsApplied} listas`,
            );
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err);
            if (/cancel/i.test(msg) || this.syncProgress.stage === 'cancelled') {
                this.syncProgress = {
                    ...this.syncProgress,
                    running: false,
                    stage: 'cancelled',
                    currentFile: null,
                    error: null,
                };
                this.showToast('Sincronización cancelada');
            } else {
                this.syncError = msg || 'No se pudo completar la sincronización LAN';
                this.syncProgress = {
                    ...this.syncProgress,
                    running: false,
                    stage: 'error',
                    error: this.syncError,
                };
                this.showToast(this.syncError);
            }
        } finally {
            this.syncBusy = false;
        }
    }

    async cancelLanSyncClient(): Promise<void> {
        if (!this.syncBusy && !this.syncProgress.running) return;
        try {
            await cancelLanSyncClientCmd();
        } catch {
            // Backend may have already finished or cancelled
        }
    }

    async loadSyncPairing(force = false): Promise<SyncPairing | null> {
        if (this.syncPairingLoaded && !force) return this.savedSyncPairing;
        this.syncPairingLoaded = true;
        try {
            this.savedSyncPairing = await loadSyncPairingCmd();
        } catch {
            this.savedSyncPairing = null;
        }
        return this.savedSyncPairing;
    }

    async forgetSyncPairing(): Promise<void> {
        try {
            await forgetSyncPairingCmd();
        } catch {
            // Best effort; the in-memory pairing is dropped either way.
        }
        this.savedSyncPairing = null;
        this.syncPairingLoaded = true;
    }

    // --- Settings ---

    async updateSettings(patch: Partial<AppSettings>): Promise<void> {
        const discordKeys: (keyof AppSettings)[] = [
            'enableDiscordRichPresence',
            'discordShowCover',
            'discordShowTechnical',
            'discordShowButtons',
            'discordStatusDisplay',
            'discordIdlePresence',
        ];
        const discordChanged = discordKeys.some((key) => key in patch);
        const prevFollowCover = this.settings.followAlbumCoverColor;
        const prevGapless = this.settings.gaplessPlayback;
        const prevCrossfade = this.settings.crossfadeSeconds;
        this.settings = { ...this.settings, ...patch };
        saveStoredJson(SETTINGS_STORAGE_KEY, this.settings);

        if (prevGapless !== this.settings.gaplessPlayback || prevCrossfade !== this.settings.crossfadeSeconds) {
            this.preloadNextIfNeeded();
        }

        if ('bloomIntensity' in patch && this.playback.isPlaying && !this.playback.isPaused) {
            this.ensurePolling();
        }

        if (prevFollowCover !== this.settings.followAlbumCoverColor) {
            if (this.settings.followAlbumCoverColor) {
                void this.refreshAccentColor(this.playback.currentTrack?.artworkId ?? null);
            } else {
                this.setDynamicAccent(null);
            }
        }

        try {
            await updateSettingsCmd(this.settings);
        } catch {
            // ignore
        }

        // After the backend has the new options, rebuild the presence with them.
        if (discordChanged) {
            void this.syncDiscordPresence(true);
        }
    }

    toggleTheme(): void {
        const next = this.effectiveTheme === 'dark' ? 'light' : 'dark';
        void this.updateSettings({ theme: next });
    }

    setSynesthesiaTuning(partial: Partial<SynesthesiaTuning>): void {
        this.synesthesiaTuning = clampSynesthesiaTuning(partial, this.synesthesiaTuning);
        saveStoredJson(SYNESTHESIA_TUNING_KEY, this.synesthesiaTuning);
    }

    resetSynesthesiaTuning(): void {
        this.synesthesiaTuning = { ...DEFAULT_SYNESTHESIA_TUNING };
        saveStoredJson(SYNESTHESIA_TUNING_KEY, this.synesthesiaTuning);
    }

    saveSynesthesiaProfile(name: string): void {
        const trimmed = name.trim();
        if (!trimmed) return;
        const style: BloomStyle = this.settings.bloomStyle ?? 'bokeh';
        const tuning: SynesthesiaTuning = { ...this.synesthesiaTuning };
        const key = trimmed.toLowerCase();
        const existingIdx = this.synesthesiaProfiles.findIndex(
            (p) => p.name.toLowerCase() === key,
        );
        if (existingIdx >= 0) {
            const updated = [...this.synesthesiaProfiles];
            updated[existingIdx] = { ...updated[existingIdx], name: trimmed, style, tuning };
            this.synesthesiaProfiles = updated;
        } else {
            const profile: SynesthesiaProfile = {
                id: `sp-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
                name: trimmed,
                style,
                tuning,
            };
            this.synesthesiaProfiles = [profile, ...this.synesthesiaProfiles].slice(
                0,
                MAX_SYNESTHESIA_PROFILES,
            );
        }
        saveStoredJson(SYNESTHESIA_PROFILES_KEY, this.synesthesiaProfiles);
    }

    deleteSynesthesiaProfile(id: string): void {
        const next = this.synesthesiaProfiles.filter((p) => p.id !== id);
        if (next.length === this.synesthesiaProfiles.length) return;
        this.synesthesiaProfiles = next;
        saveStoredJson(SYNESTHESIA_PROFILES_KEY, this.synesthesiaProfiles);
    }

    applySynesthesiaProfile(profile: SynesthesiaProfile): void {
        this.setSynesthesiaTuning(profile.tuning);
        void this.updateSettings({ bloomStyle: profile.style });
    }

    destroy(): void {
        for (const cleanup of this.listenerCleanups) cleanup();
        this.listenerCleanups = [];
        this.unlistenMediaControl?.();
        this.unlistenMediaControl = null;
        this.unlistenPlaybackStateChanged?.();
        this.unlistenPlaybackStateChanged = null;
        this.unlistenUpdateProgress?.();
        this.unlistenUpdateProgress = null;
        this.unlistenSyncProgress?.();
        this.unlistenSyncProgress = null;
        this.unlistenSyncControl?.();
        this.unlistenSyncControl = null;
        this.unlistenOpenAudioFiles?.();
        this.unlistenOpenAudioFiles = null;
        this.unlistenFloatingClosed?.();
        this.unlistenFloatingClosed = null;
        this.stopPolling();
        if (this.volumeRaf) {
            cancelAnimationFrame(this.volumeRaf);
            this.volumeRaf = 0;
        }
        if (this.autoIndexTimer) {
            clearTimeout(this.autoIndexTimer);
            this.autoIndexTimer = null;
        }
        if (this.updateCheckTimer) {
            clearTimeout(this.updateCheckTimer);
            this.updateCheckTimer = null;
        }
        if (this.sleepTimerInterval) {
            clearInterval(this.sleepTimerInterval);
            this.sleepTimerInterval = null;
        }
        if (this.artistImageSaveTimer) {
            clearTimeout(this.artistImageSaveTimer);
            this.artistImageSaveTimer = null;
            saveStoredJson(ARTIST_IMAGES_KEY, Object.fromEntries(this.artistImageStore));
        }
        this.dismissToast();
    }
}

export const appStore = new AppStore();
