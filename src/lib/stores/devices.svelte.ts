import {
    getLanSyncNowPlayingCmd,
    isTauriRuntime,
    playOnPairedPcCmd,
    sendLanSyncControlCmd,
} from '../api';
import type { SyncNowPlaying } from '../types';
import { appStore } from './app.svelte';

const POLL_MS = 4000;
const RECONCILE_MS = 2500;
const DRIFT_MS = 750;

export interface ResonanceSession {
    devices: string[];
}

/** Sessions of the paired device: tune without moving it, or make it follow ours. */
class DeviceSessionsStore {
    remote = $state<SyncNowPlaying | null>(null);
    /** Local clock of the last poll; `updatedAt` comes as 0 from the LAN server. */
    remoteAt = $state(0);
    tuning = $state(false);
    resonance = $state<ResonanceSession | null>(null);

    private tuneResume = false;
    private pollTimer: ReturnType<typeof setInterval> | null = null;
    private reconcileTimer: ReturnType<typeof setInterval> | null = null;
    private reconciling = false;

    get paired(): boolean {
        return Boolean(appStore.savedSyncPairing);
    }

    get remoteName(): string {
        return this.remote?.device || 'PC';
    }

    async poll(): Promise<void> {
        if (!isTauriRuntime() || !appStore.savedSyncPairing) {
            this.remote = null;
            return;
        }
        try {
            this.remote = await getLanSyncNowPlayingCmd();
            this.remoteAt = Date.now();
        } catch {
            this.remote = null;
        }
    }

    startPolling(): void {
        if (this.pollTimer) return;
        void this.poll();
        this.pollTimer = setInterval(() => void this.poll(), POLL_MS);
    }

    stopPolling(): void {
        if (!this.pollTimer) return;
        clearInterval(this.pollTimer);
        this.pollTimer = null;
    }

    /** Pause this device exactly where it is and mirror the remote one. */
    async tune(): Promise<boolean> {
        if (!isTauriRuntime() || !appStore.savedSyncPairing) {
            appStore.showToast('No hay un equipo emparejado');
            return false;
        }
        if (this.resonance) {
            appStore.showToast('En resonancia todos comparten la misma sesión');
            return false;
        }
        if (this.tuning) return true;
        if (!this.remote) {
            appStore.showToast('El equipo no responde');
            return false;
        }
        const pb = appStore.playback;
        this.tuneResume = Boolean(pb.currentTrack) && pb.isPlaying && !pb.isPaused;
        if (this.tuneResume) await appStore.togglePlayPause();
        this.tuning = true;
        return true;
    }

    async untune(): Promise<void> {
        if (!this.tuning) return;
        this.tuning = false;
        const resume = this.tuneResume;
        this.tuneResume = false;
        const pb = appStore.playback;
        if (resume && pb.currentTrack && (!pb.isPlaying || pb.isPaused)) {
            await appStore.togglePlayPause();
        }
    }

    async remoteControl(action: 'toggle' | 'next' | 'previous'): Promise<void> {
        try {
            await sendLanSyncControlCmd(action);
            setTimeout(() => void this.poll(), 350);
        } catch {
            appStore.showToast('No se pudo controlar el equipo');
        }
    }

    async seekRemote(positionMs: number): Promise<void> {
        try {
            await sendLanSyncControlCmd('seek', Math.max(0, Math.round(positionMs)));
            setTimeout(() => void this.poll(), 350);
        } catch {
            appStore.showToast('No se pudo mover la reproducción remota');
        }
    }

    /** Local session is the host; every selected device follows it. */
    async startResonance(devices: string[]): Promise<boolean> {
        if (!isTauriRuntime() || !appStore.savedSyncPairing) {
            appStore.showToast('Empareja un equipo antes de crear una resonancia');
            return false;
        }
        if (this.resonance) return true;
        const members = [...new Set(devices.filter(Boolean))];
        if (members.length === 0) {
            appStore.showToast('Elige al menos un equipo');
            return false;
        }
        const track = appStore.playback.currentTrack;
        if (!track) {
            appStore.showToast('Reproduce una canción antes de crear una resonancia');
            return false;
        }
        if (this.tuning) await this.untune();
        try {
            await playOnPairedPcCmd(track.path);
            await wait(700);
            await this.pushState(true);
            this.resonance = { devices: members };
            this.reconcileTimer = setInterval(() => void this.reconcile(), RECONCILE_MS);
            appStore.showToast(`Resonancia · ${members.length + 1} equipos`);
            return true;
        } catch (err) {
            appStore.showToast(errorMessage(err, 'No se pudo iniciar la resonancia'));
            return false;
        }
    }

    stopResonance(): void {
        this.endResonance(true);
    }

    private endResonance(notify: boolean): void {
        if (!this.resonance) return;
        if (this.reconcileTimer) {
            clearInterval(this.reconcileTimer);
            this.reconcileTimer = null;
        }
        this.resonance = null;
        if (notify) appStore.showToast('Resonancia cerrada · cada equipo sigue su sesión');
    }

    private async pushState(forcePlay: boolean): Promise<void> {
        const pb = appStore.playback;
        await sendLanSyncControlCmd('seek', Math.max(0, Math.round(pb.positionMs)));
        const playing = forcePlay || (pb.isPlaying && !pb.isPaused);
        await sendLanSyncControlCmd(playing ? 'play' : 'pause');
    }

    // shortcut: one paired remote, drift corrected by seeking; multi-device clocks
    // need the protocol work planned for the 7.1 mode.
    private async reconcile(): Promise<void> {
        if (!this.resonance || this.reconciling) return;
        this.reconciling = true;
        try {
            const remote = await getLanSyncNowPlayingCmd();
            this.remote = remote;
            this.remoteAt = Date.now();
            const track = appStore.playback.currentTrack;
            if (!remote?.title || !track) return;
            const localTitle = (track.title || track.fileName).trim().toLowerCase();
            if (remote.title.trim().toLowerCase() !== localTitle) {
                try {
                    await playOnPairedPcCmd(track.path);
                    await wait(700);
                    await this.pushState(true);
                } catch (err) {
                    this.endResonance(false);
                    appStore.showToast(
                        errorMessage(err, 'La resonancia se cerró: el equipo no tiene esa canción'),
                    );
                }
                return;
            }
            const localPlaying = appStore.playback.isPlaying && !appStore.playback.isPaused;
            if (localPlaying && !remote.isPlaying) {
                await sendLanSyncControlCmd('play');
                return;
            }
            if (!localPlaying && remote.isPlaying) {
                await sendLanSyncControlCmd('pause');
                return;
            }
            if (localPlaying) {
                const drift = appStore.playback.positionMs - remote.positionMs;
                if (Math.abs(drift) > DRIFT_MS) {
                    await sendLanSyncControlCmd(
                        'seek',
                        Math.max(0, Math.round(appStore.playback.positionMs)),
                    );
                }
            }
        } catch {
            // Remote offline or a transient failure: keep the session and retry next tick.
        } finally {
            this.reconciling = false;
        }
    }
}

function wait(ms: number): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

function errorMessage(err: unknown, fallback: string): string {
    return err instanceof Error ? err.message : typeof err === 'string' ? err : fallback;
}

export const deviceSessions = new DeviceSessionsStore();
