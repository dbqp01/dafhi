import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getPlaybackProgressCmd, getPlaybackStateCmd, isTauriRuntime } from '../api';
import type { Track } from '../types';

// ~30 Hz keeps the progress bar smooth while the mini player costs little CPU.
const POLL_MS = 33;

/**
 * Lightweight playback mirror for auxiliary windows (the floating player).
 * Reads the Rust engine directly, so it keeps working while the main WebView is
 * hidden and suspended in the tray.
 */
export class AuxPlayback {
    isPlaying = $state(false);
    isPaused = $state(false);
    track = $state.raw<Track | null>(null);
    positionMs = $state(0);
    durationMs = $state(0);

    private timer: ReturnType<typeof setInterval> | null = null;
    private unlisten: UnlistenFn | null = null;
    private inFlight = false;
    private lastTrackId: number | null = null;

    async start(): Promise<void> {
        if (!isTauriRuntime() || this.timer !== null) return;
        try {
            this.unlisten = await listen('playback-state-changed', () => {
                void this.syncState();
            });
        } catch {
            // Restricted environment; polling still keeps the basics alive.
        }
        this.timer = setInterval(() => void this.tick(), POLL_MS);
        await this.syncState();
    }

    stop(): void {
        if (this.timer !== null) clearInterval(this.timer);
        this.timer = null;
        this.unlisten?.();
        this.unlisten = null;
    }

    private async tick(): Promise<void> {
        if (this.inFlight) return;
        this.inFlight = true;
        try {
            const progress = await getPlaybackProgressCmd();
            this.positionMs = progress.positionMs;
            this.durationMs = progress.durationMs;
            this.isPlaying = progress.isPlaying;
            this.isPaused = progress.isPaused;
            if (progress.trackId !== this.lastTrackId) {
                await this.syncState();
            }
        } catch {
            // Backend unavailable; keep the last snapshot.
        } finally {
            this.inFlight = false;
        }
    }

    private async syncState(): Promise<void> {
        try {
            const state = await getPlaybackStateCmd();
            this.lastTrackId = state.currentTrack?.id ?? null;
            this.track = state.currentTrack;
            this.positionMs = state.positionMs;
            this.durationMs = state.durationMs;
            this.isPlaying = state.isPlaying;
            this.isPaused = state.isPaused;
        } catch {
            // Ignore; the next poll retries.
        }
    }
}
