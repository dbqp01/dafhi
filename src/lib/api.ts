import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { openUrl } from '@tauri-apps/plugin-opener';
import { isMobile } from './mobile';
import type {
    AccentPalette,
    Album,
    AppSettings,
    ArtistInfo,
    AutoEqModel,
    AutoEqProfile,
    CustomPlaylist,
    DirectoryListing,
    DiscoveredSyncServer,
    EqSettings,
    FloatingBounds,
    Folder,
    Job,
    LibrarySnapshot,
    LocalAlignStatus,
    LocalSyncPlan,
    LyricsLine,
    LyricsResult,
    PlaybackProgress,
    PlaybackState,
    Playlist,
    SimilarTrack,
    SyncNowPlaying,
    SyncPairing,
    SyncProfile,
    SyncRemoteAction,
    SyncResult,
    SyncServerInfo,
    Track,
    TrackAnalysis,
    UpdateInfo,
} from './types';

export function isTauriRuntime(): boolean {
    return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function resolveArtworkUrl(artworkId: string | null | undefined): string | null {
    if (!artworkId) return null;
    const trimmed = artworkId.trim();
    if (!trimmed) return null;
    if (
        trimmed.startsWith('http://') ||
        trimmed.startsWith('https://') ||
        trimmed.startsWith('data:') ||
        trimmed.startsWith('asset:')
    ) {
        return trimmed;
    }
    if (isTauriRuntime()) {
        return convertFileSrc(trimmed);
    }
    return null;
}

export function formatDuration(ms: number): string {
    if (!Number.isFinite(ms) || ms <= 0) return '0:00';
    const totalSeconds = Math.floor(ms / 1000);
    const hours = Math.floor(totalSeconds / 3600);
    const minutes = Math.floor((totalSeconds % 3600) / 60);
    const seconds = totalSeconds % 60;
    const secStr = seconds < 10 ? `0${seconds}` : `${seconds}`;
    if (hours > 0) {
        const minStr = minutes < 10 ? `0${minutes}` : `${minutes}`;
        return `${hours}:${minStr}:${secStr}`;
    }
    return `${minutes}:${secStr}`;
}

function formatArtists(primary: string[], fallback: string[]): string {
    if (primary.length > 0) return primary.join(', ');
    if (fallback.length > 0) return fallback.join(', ');
    return 'Artista desconocido';
}

export function formatTrackArtist(track: Pick<Track, 'artists' | 'albumArtists'>): string {
    return formatArtists(track.artists, track.albumArtists);
}

export function formatAlbumArtist(album: Pick<Album, 'albumArtists' | 'artists'>): string {
    return formatArtists(album.albumArtists, album.artists);
}

/** Strips noisy parentheticals (feat., remaster, deluxe) and clamps overly long titles for compact bars. */
export function formatCompactTrackTitle(title: string | null | undefined, fallback = ''): string {
    const raw = (title || fallback).trim();
    if (!raw) return 'Sin título';
    const cleaned = raw
        .replace(/\s*[\(\[]\s*(?:feat\.?|ft\.?|with|featuring|remaster(?:ed)?|deluxe|bonus|explicit|radio edit|version)[^\)\]]*[\)\]]/gi, '')
        .replace(/\s+(?:feat\.?|ft\.?)\s+.+$/i, '')
        .trim();
    const out = cleaned || raw;
    return out.length > 38 ? `${out.slice(0, 37).trimEnd()}…` : out;
}

/** Collapses long multi-artist / feat. lists into "Primary · +N más" for compact surfaces. */
export function formatCompactTrackArtist(track: Pick<Track, 'artists' | 'albumArtists'>): string {
    const list = (track.artists.length > 0 ? track.artists : track.albumArtists)
        .flatMap((a) => a.split(/\s*(?:,|&|;|feat\.?|ft\.?|x)\s*/i))
        .map((s) => s.trim())
        .filter(Boolean);
    if (list.length === 0) return 'Artista desconocido';
    if (list.length === 1) return list[0];
    if (list.length === 2 && list[0].length + list[1].length <= 28) {
        return `${list[0]}, ${list[1]}`;
    }
    return `${list[0]} · +${list.length - 1} más`;
}

export async function openExternalUrl(url: string): Promise<void> {
    if (!url) return;
    if (isTauriRuntime()) {
        await openUrl(url);
    } else {
        window.open(url, '_blank', 'noopener,noreferrer');
    }
}

// --- Window controls ---

export async function minimizeWindow(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
        await getCurrentWindow().minimize();
    } catch {
        await invoke('window_minimize');
    }
}

export async function toggleMaximizeWindow(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
        await getCurrentWindow().toggleMaximize();
    } catch {
        await invoke('window_toggle_maximize');
    }
}

export async function closeWindow(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
        await getCurrentWindow().close();
    } catch {
        await invoke('window_close');
    }
}

export async function openFloatingPlayerCmd(bounds?: FloatingBounds | null): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('open_floating_player', { bounds: bounds ?? null });
}

export async function closeFloatingPlayerCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('close_floating_player');
}

export async function focusMainWindowCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('focus_main_window');
}

export async function auxPlayerControlCmd(
    action: 'toggle' | 'play' | 'pause' | 'next' | 'previous' | 'seek',
    positionMs?: number,
): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('aux_player_control', { action, positionMs: positionMs ?? null, volume: null });
}

// --- Library / Database IPC ---

export async function addFolder(path: string): Promise<Folder> {
    return invoke<Folder>('add_folder', { path });
}

export async function removeFolder(folderId: number): Promise<void> {
    return invoke<void>('remove_folder', { folderId });
}

export async function listDirectoryEntries(path?: string): Promise<DirectoryListing> {
    if (!isTauriRuntime()) {
        return {
            currentPath: path || '/storage/emulated/0',
            parentPath: null,
            entries: [],
            quickPaths: [],
        };
    }
    return invoke<DirectoryListing>('list_directory_entries', { path: path ?? null });
}

/**
 * Opens the native OS folder picker dialog on desktop via @tauri-apps/plugin-dialog.
 * Returns:
 * - string: selected folder path
 * - null: user cancelled the dialog
 * - undefined: native dialog is unavailable (caller should fall back to FolderPickerModal)
 */
async function pickNativeFolder(): Promise<string | null | undefined> {
    if (!isTauriRuntime()) return undefined;
    try {
        const selected = await openDialog({
            directory: true,
            multiple: false,
            title: 'Select Music Folder',
        });
        if (typeof selected === 'string') {
            return selected;
        }
        if (Array.isArray(selected)) {
            return selected[0] ?? null;
        }
        return null;
    } catch {
        return undefined;
    }
}

/**
 * One folder-picking flow for every view: native desktop dialog when available,
 * otherwise signal the caller to fall back to FolderPickerModal.
 */
export async function pickFolder(): Promise<{ path: string | null; useModal: boolean }> {
    if (!isMobile()) {
        const selected = await pickNativeFolder();
        if (selected !== undefined) return { path: selected, useModal: false };
    }
    return { path: null, useModal: true };
}

export async function indexLibrary(): Promise<number> {
    if (!isTauriRuntime()) return 0;
    return invoke<number>('index_library');
}

export async function analyzeTrackCmd(
    trackId: number,
    force = false,
): Promise<TrackAnalysis> {
    return invoke<TrackAnalysis>('analyze_track', { trackId, force });
}

export async function analyzeLibraryCmd(
    limit?: number | null,
    force = false,
): Promise<string> {
    return invoke<string>('analyze_library', { limit: limit ?? null, force });
}

export async function getTrackAnalysisCmd(trackId: number): Promise<TrackAnalysis | null> {
    if (!isTauriRuntime()) return null;
    return invoke<TrackAnalysis | null>('get_track_analysis', { trackId });
}

export async function findSimilarTracksCmd(
    trackId: number,
    limit = 20,
): Promise<SimilarTrack[]> {
    if (!isTauriRuntime()) return [];
    return invoke<SimilarTrack[]>('find_similar_tracks', { trackId, limit });
}

export async function getJobCmd(jobId: string): Promise<Job | null> {
    if (!isTauriRuntime()) return null;
    return invoke<Job | null>('get_job', { jobId });
}

export async function getFoldersCmd(): Promise<Folder[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Folder[]>('get_folders');
}

export async function getTracksCmd(search?: string | null): Promise<Track[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Track[]>('get_tracks', { search: search ?? null });
}

export async function getPlaylistsCmd(): Promise<Playlist[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Playlist[]>('get_playlists');
}

export async function getLibrarySnapshot(): Promise<LibrarySnapshot> {
    if (!isTauriRuntime()) {
        return {
            folders: [],
            tracks: [],
            albums: [],
            artists: [],
            genres: [],
            playlists: [],
            customPlaylists: [],
        };
    }
    return invoke<LibrarySnapshot>('get_library_snapshot');
}

export async function getPlaylistEntries(path: string): Promise<string[]> {
    if (!isTauriRuntime()) return [];
    return invoke<string[]>('get_playlist_entries', { path });
}

export async function createPlaylist(
    name: string,
    trackPaths: string[],
    createdAt?: number,
): Promise<CustomPlaylist> {
    return invoke<CustomPlaylist>('create_playlist', { name, trackPaths, createdAt });
}

export async function setPlaylistTracks(path: string, trackPaths: string[]): Promise<void> {
    return invoke<void>('set_playlist_tracks', { path, trackPaths });
}

export async function renamePlaylist(path: string, name: string): Promise<CustomPlaylist> {
    return invoke<CustomPlaylist>('rename_playlist', { path, name });
}

export async function deletePlaylist(path: string): Promise<void> {
    return invoke<void>('delete_playlist', { path });
}

export async function setTrackRating(trackId: number, rating: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('set_track_rating', { trackId, rating });
}

export async function setTrackLove(trackId: number, love: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('set_track_love', { trackId, love });
}

/// Files queued by an OS file association or a second app launch.
export async function takePendingOpenFilesCmd(): Promise<string[]> {
    if (!isTauriRuntime()) return [];
    return invoke<string[]>('take_pending_open_files');
}

// --- Audio Engine IPC ---

export async function playTrackCmd(track: Track): Promise<PlaybackState> {
    return invoke<PlaybackState>('play_track', { track });
}

export async function pausePlaybackCmd(): Promise<PlaybackState> {
    return invoke<PlaybackState>('pause_playback');
}

export async function resumePlaybackCmd(): Promise<PlaybackState> {
    return invoke<PlaybackState>('resume_playback');
}

export async function stopPlaybackCmd(): Promise<PlaybackState> {
    return invoke<PlaybackState>('stop_playback');
}

export async function seekPlaybackCmd(positionMs: number): Promise<PlaybackState> {
    return invoke<PlaybackState>('seek_playback', { positionMs: Math.max(0, Math.round(positionMs)) });
}

export async function setRestoredTrackCmd(track: Track, positionMs: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('set_restored_track', {
        track,
        positionMs: Math.max(0, Math.round(positionMs)),
    });
}

export async function setVolumeCmd(volume: number, persist = true): Promise<PlaybackState> {
    return invoke<PlaybackState>('set_volume', {
        volume: Math.max(0, Math.min(1, volume)),
        persist,
    });
}

export async function preloadNextTrackCmd(track: Track | null): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('preload_next_track', { track });
}

export async function getPlaybackStateCmd(): Promise<PlaybackState> {
    return invoke<PlaybackState>('get_playback_state');
}

export async function getPlaybackProgressCmd(): Promise<PlaybackProgress> {
    return invoke<PlaybackProgress>('get_playback_progress');
}

export async function setAudioMeterEnabledCmd(enabled: boolean): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('set_audio_meter_enabled', { enabled });
}

// --- Integrations IPC ---

export async function getLyricsCmd(
    track: Track,
    allowOnline: boolean,
    saveLrc: boolean,
    force = false,
): Promise<LyricsResult> {
    return invoke<LyricsResult>('get_lyrics', { track, allowOnline, saveLrc, force });
}

export async function alignLyricsLocalCmd(
    track: Track,
    lyricsText: string,
    lyricsLines: LyricsLine[],
    saveLrc: boolean,
    plan: LocalSyncPlan,
    repair: boolean,
): Promise<LyricsResult> {
    return invoke<LyricsResult>('align_lyrics_local', {
        track,
        lyricsText,
        lyricsLines,
        saveLrc,
        plan,
        repair,
    });
}

export async function saveLyricsTimingCmd(track: Track, lrc: string): Promise<string> {
    if (!isTauriRuntime()) throw new Error('Guardar la letra solo está disponible en la app.');
    return invoke<string>('save_lyrics_timing', { track, lrc });
}

export async function localAlignStatusCmd(plan: LocalSyncPlan): Promise<LocalAlignStatus> {
    return invoke<LocalAlignStatus>('local_align_status', { plan });
}

export async function prepareLocalAlignCmd(plan: LocalSyncPlan): Promise<LocalAlignStatus> {
    return invoke<LocalAlignStatus>('prepare_local_align', { plan });
}

export async function cancelLocalAlignDownloadCmd(): Promise<void> {
    return invoke<void>('cancel_local_align_download');
}

export async function removeLocalAlignModelCmd(): Promise<LocalAlignStatus> {
    return invoke<LocalAlignStatus>('remove_local_align_model');
}

export async function getArtistInfoCmd(
    artistName: string,
    refreshDays?: number,
): Promise<ArtistInfo> {
    return invoke<ArtistInfo>('get_artist_info', { artistName, refreshDays });
}

export async function extractAccentPaletteCmd(artworkPath: string): Promise<AccentPalette | null> {
    if (!isTauriRuntime()) return null;
    return invoke<AccentPalette | null>('extract_accent_color', { artworkPath });
}

export async function updateDiscordPresenceCmd(
    track: Track | null,
    isPlaying: boolean,
    positionMs: number,
    source: string | null,
): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('update_discord_presence', {
        track,
        isPlaying,
        positionMs: Math.max(0, Math.round(positionMs)),
        source,
    });
}

export async function clearDiscordPresenceCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('clear_discord_presence');
}

// --- Settings IPC ---

export async function getSettingsCmd(): Promise<AppSettings> {
    return invoke<AppSettings>('get_settings');
}

export async function updateSettingsCmd(
    settings: AppSettings,
    persist = true,
): Promise<AppSettings> {
    if (!isTauriRuntime()) return settings;
    return invoke<AppSettings>('update_settings', { settings, persist });
}

// --- Equalizer, History & OS Integration IPC ---

export async function getEqualizerCmd(): Promise<EqSettings> {
    if (!isTauriRuntime()) {
        return {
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
    }
    return invoke<EqSettings>('get_equalizer');
}

export async function setEqualizerCmd(eq: EqSettings, persist = true): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('set_equalizer', { equalizer: eq, persist });
}

export async function listOutputDevicesCmd(): Promise<string[]> {
    if (!isTauriRuntime()) return [];
    return invoke<string[]>('list_output_devices');
}

export async function searchAutoEqModels(query: string): Promise<AutoEqModel[]> {
    if (!isTauriRuntime()) return [];
    return invoke<AutoEqModel[]>('search_autoeq_models', { query });
}

export async function getAutoEqProfile(modelPath: string): Promise<AutoEqProfile> {
    return invoke<AutoEqProfile>('get_autoeq_profile', { modelPath });
}

export async function importAutoEqProfile(
    name: string,
    content: string,
): Promise<AutoEqProfile> {
    return invoke<AutoEqProfile>('import_autoeq_profile', { name, content });
}

export async function recordTrackPlayCmd(trackId: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('record_track_play', { trackId });
}

export async function recordTrackSkipCmd(trackId: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('record_track_skip', { trackId });
}

export async function getRecentlyPlayedCmd(limit = 20): Promise<Track[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Track[]>('get_recently_played', { limit });
}

export async function getMostPlayedCmd(limit = 16): Promise<Track[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Track[]>('get_most_played', { limit });
}

export async function getLovedTracksCmd(): Promise<Track[]> {
    if (!isTauriRuntime()) return [];
    return invoke<Track[]>('get_loved_tracks');
}

export async function revealInFolderCmd(path: string): Promise<void> {
    if (!isTauriRuntime() || !path) return;
    return invoke<void>('reveal_in_folder', { path });
}

export async function installedWallpaperTargetCmd(): Promise<string | null> {
    return invoke<string | null>('installed_wallpaper_target');
}

export async function installWallpaperProjectCmd(destination: string): Promise<string> {
    if (!isTauriRuntime()) return '';
    return invoke<string>('install_wallpaper_project', { destination });
}

export async function updateTrayCmd(title: string | null, artist: string | null, playing: boolean): Promise<void> {
    return invoke<void>('update_tray', { title, artist, playing });
}

// --- Updater IPC ---

export async function checkForUpdatesCmd(): Promise<UpdateInfo> {
    if (!isTauriRuntime()) {
        return {
            available: false,
            currentVersion: '0.0.0',
            latestVersion: '0.0.0',
            releaseNotes: '',
            releaseUrl: 'https://github.com/dbqp01/ciacco/releases/latest',
            downloadUrl: null,
            assetName: null,
            assetSize: null,
            canAutoInstall: false,
        };
    }
    return invoke<UpdateInfo>('check_for_updates');
}

export async function installUpdateCmd(): Promise<string> {
    if (!isTauriRuntime()) {
        throw new Error('Actualizador no disponible fuera de Tauri');
    }
    return invoke<string>('install_update');
}

// --- LAN Sync IPC ---

export async function startLanSyncServerCmd(profile: SyncProfile): Promise<SyncServerInfo> {
    if (!isTauriRuntime()) {
        throw new Error('Sincronización LAN no disponible fuera de Tauri');
    }
    return invoke<SyncServerInfo>('start_lan_sync_server', { profile });
}

export async function stopLanSyncServerCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('stop_lan_sync_server');
}

export async function discoverLanSyncServersCmd(): Promise<DiscoveredSyncServer[]> {
    if (!isTauriRuntime()) return [];
    return invoke<DiscoveredSyncServer[]>('discover_lan_sync_servers');
}

export async function getLanSyncNowPlayingCmd(): Promise<SyncNowPlaying | null> {
    if (!isTauriRuntime()) return null;
    return invoke<SyncNowPlaying | null>('get_lan_sync_now_playing');
}

export async function getLanSyncStatusCmd(): Promise<SyncServerInfo> {
    if (!isTauriRuntime()) {
        return {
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
    }
    return invoke<SyncServerInfo>('get_lan_sync_status');
}

export async function startLanSyncClientCmd(
    pairingUrl: string,
    token?: string | null,
    targetDir?: string | null,
): Promise<SyncResult> {
    if (!isTauriRuntime()) {
        throw new Error('Sincronización LAN no disponible fuera de Tauri');
    }
    return invoke<SyncResult>('start_lan_sync_client', {
        pairingUrl,
        token: token ?? null,
        targetDir: targetDir ?? null,
    });
}

export async function cancelLanSyncClientCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('cancel_lan_sync_client');
}

export async function sendLanSyncControlCmd(
    action: SyncRemoteAction,
    positionMs?: number | null,
    volume?: number | null,
    serveRelPath?: string | null,
): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('send_lan_sync_control', {
        action,
        positionMs: positionMs ?? null,
        volume: volume ?? null,
        serveRelPath: serveRelPath ?? null,
    });
}

export async function playOnPairedPcCmd(trackPath: string): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('play_on_paired_pc', { trackPath });
}

export async function saveSyncPairingCmd(
    url: string,
    token?: string | null,
): Promise<SyncPairing | null> {
    if (!isTauriRuntime()) return null;
    return invoke<SyncPairing>('save_sync_pairing', { url, token: token ?? null });
}

export async function loadSyncPairingCmd(): Promise<SyncPairing | null> {
    if (!isTauriRuntime()) return null;
    return invoke<SyncPairing | null>('load_sync_pairing');
}

export async function forgetSyncPairingCmd(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('forget_sync_pairing');
}
