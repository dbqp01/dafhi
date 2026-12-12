<script lang="ts">
    import { onMount } from 'svelte';
    import { Monitor, Pause, Play, SkipBack, SkipForward } from 'lucide-svelte';
    import { getLanSyncNowPlayingCmd, isTauriRuntime, sendLanSyncControlCmd } from '../api';
    import { appStore } from '../stores/app.svelte';
    import type { SyncNowPlaying } from '../types';
    import CoverArt from './CoverArt.svelte';

    let remote = $state<SyncNowPlaying | null>(null);
    let now = $state(Date.now());

    const paired = $derived(Boolean(appStore.savedSyncPairing));
    const visible = $derived(paired && Boolean(remote?.title));
    const playing = $derived(Boolean(remote?.isPlaying));

    // Extrapolate the PC position from the last poll so the line keeps moving.
    const positionMs = $derived.by(() => {
        if (!remote) return 0;
        const drift = playing && remote.updatedAt > 0 ? Math.max(0, now - remote.updatedAt) : 0;
        const pos = remote.positionMs + drift;
        return remote.durationMs > 0 ? Math.min(pos, remote.durationMs) : pos;
    });
    const progress = $derived(remote && remote.durationMs > 0 ? positionMs / remote.durationMs : 0);

    // The mirrored library usually has the same track, so its cover can travel too.
    const artworkId = $derived.by(() => {
        const np = remote;
        if (!np?.title) return null;
        const title = np.title.trim().toLowerCase();
        const artist = np.artist?.trim().toLowerCase() ?? '';
        const hit = appStore.tracks.find((track) => {
            if (track.title.trim().toLowerCase() !== title) return false;
            if (!artist) return true;
            const names = (track.artists.length > 0 ? track.artists : track.albumArtists)
                .join(', ')
                .toLowerCase();
            return names === artist;
        });
        return hit?.artworkId ?? null;
    });

    let controlling = $state(false);
    let controlTimer: ReturnType<typeof setTimeout> | null = null;

    // The PC owns the queue; forward the action and re-read its live state.
    async function control(action: 'toggle' | 'next' | 'previous') {
        if (controlling) return;
        controlling = true;
        try {
            await sendLanSyncControlCmd(action);
            controlTimer = setTimeout(() => {
                controlTimer = null;
                void poll();
            }, 350);
        } catch {
            appStore.showToast('No se pudo controlar el PC');
        } finally {
            controlling = false;
        }
    }

    let polling = false;
    let pollQueued = false;
    async function poll() {
        if (document.hidden) return;
        if (!appStore.savedSyncPairing) {
            remote = null;
            return;
        }
        if (polling) {
            pollQueued = true;
            return;
        }
        polling = true;
        try {
            remote = await getLanSyncNowPlayingCmd();
        } catch {
            remote = null;
        } finally {
            polling = false;
            if (pollQueued) {
                pollQueued = false;
                void poll();
            }
        }
    }

    let pageVisible = $state(true);

    onMount(() => {
        if (!isTauriRuntime()) return;
        void appStore.loadSyncPairing();
        pageVisible = !document.hidden;
        const onVisible = () => {
            pageVisible = !document.hidden;
        };
        document.addEventListener('visibilitychange', onVisible);
        return () => {
            if (controlTimer) clearTimeout(controlTimer);
            document.removeEventListener('visibilitychange', onVisible);
        };
    });

    // Idle phones keep no timers: poll only while paired and on screen, and run
    // the 1 s progress tick only while the PC is actually playing.
    $effect(() => {
        if (!isTauriRuntime() || !appStore.savedSyncPairing || !pageVisible) return;
        void poll();
        const pollTimer = setInterval(() => void poll(), 4000);
        let tickTimer: ReturnType<typeof setInterval> | null = null;
        if (playing) {
            now = Date.now();
            tickTimer = setInterval(() => {
                now = Date.now();
            }, 1000);
        }
        return () => {
            clearInterval(pollTimer);
            if (tickTimer) clearInterval(tickTimer);
        };
    });
</script>

{#if visible}
    <aside
        class="eco-remote"
        class:with-local={Boolean(appStore.playback.currentTrack)}
        aria-label="Reproducción en {remote?.device ?? 'PC'}"
    >
        <span class="eco-device" title={remote?.device ?? 'PC'}>
            <Monitor size={13} />
            <span class="eco-device-name truncate">{remote?.device || 'PC'}</span>
        </span>
        <CoverArt
            artworkId={artworkId}
            alt={remote?.album ?? remote?.title ?? 'Reproduciendo en PC'}
            size={34}
            rounded="sm"
        />
        <span class="eco-meta">
            <span class="eco-title truncate" aria-live="polite">{remote?.title}</span>
            <span class="eco-sub truncate">
                {remote?.artist ?? 'En tu PC'}{#if !playing}, en pausa{/if}
            </span>
        </span>
        <span class="eco-controls">
            <button
                type="button"
                class="eco-ctrl"
                aria-label="Canción anterior en el PC"
                disabled={controlling}
                onclick={() => void control('previous')}
            >
                <SkipBack size={14} />
            </button>
            <button
                type="button"
                class="eco-ctrl eco-ctrl-main"
                aria-label={playing ? 'Pausar en el PC' : 'Reproducir en el PC'}
                disabled={controlling}
                onclick={() => void control('toggle')}
            >
                {#if playing}
                    <Pause size={14} />
                {:else}
                    <Play size={14} />
                {/if}
            </button>
            <button
                type="button"
                class="eco-ctrl"
                aria-label="Siguiente canción en el PC"
                disabled={controlling}
                onclick={() => void control('next')}
            >
                <SkipForward size={14} />
            </button>
        </span>
        <span class="eco-wave" class:paused={!playing} aria-hidden="true">
            <i></i><i></i><i></i>
        </span>
        <span class="eco-progress" aria-hidden="true">
            <span style:transform={`scaleX(${Math.max(0, Math.min(1, progress))})`}></span>
        </span>
    </aside>
{/if}

<style>
    .eco-remote {
        position: fixed;
        right: 16px;
        bottom: calc(var(--footer-height) + 12px);
        z-index: 35;
        display: flex;
        align-items: center;
        gap: 9px;
        width: max-content;
        max-width: min(380px, calc(100vw - 32px));
        padding: 7px 12px 7px 10px;
        border-radius: 12px;
        background: var(--surface-card);
        border: 1px solid var(--surface-card-border);
        box-shadow: var(--surface-card-shadow);
        overflow: hidden;
        animation: eco-in 420ms var(--ease-out-quart) both;
    }

    .eco-device {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        flex: 0 0 auto;
        max-width: 112px;
        padding: 3px 7px;
        border-radius: 5px;
        font-family: var(--font-mono);
        font-size: 9.5px;
        font-weight: 500;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        color: var(--accent-text);
        box-shadow: inset 0 0 0 1px var(--border-subtle);
    }

    .eco-device-name {
        min-width: 0;
    }

    .eco-meta {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
        flex: 1 1 auto;
    }

    .eco-title {
        font-size: 12.5px;
        font-weight: 600;
        letter-spacing: -0.01em;
        color: var(--text-primary);
    }

    .eco-sub {
        font-size: 11px;
        color: var(--text-muted);
    }

    .eco-controls {
        display: inline-flex;
        align-items: center;
        gap: 1px;
        flex: 0 0 auto;
    }

    .eco-ctrl {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 26px;
        height: 26px;
        padding: 0;
        border: none;
        border-radius: 50%;
        background: transparent;
        color: var(--text-secondary);
        cursor: pointer;
        transition:
            color 140ms ease,
            background-color 140ms ease;
    }

    .eco-ctrl:hover:not(:disabled) {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .eco-ctrl:disabled {
        opacity: 0.5;
        cursor: default;
    }

    .eco-ctrl:focus-visible {
        outline: 2px solid var(--accent-ring);
        outline-offset: 1px;
    }

    .eco-ctrl-main {
        color: var(--text-primary);
    }

    /* Three bars that breathe only while the PC is actually playing. */
    .eco-wave {
        display: inline-flex;
        align-items: flex-end;
        gap: 2px;
        flex: 0 0 auto;
        height: 14px;
    }

    .eco-wave i {
        width: 2px;
        height: 100%;
        border-radius: 1px;
        background: var(--accent-color);
        transform-origin: bottom;
        animation: eco-bar 900ms ease-in-out infinite alternate;
    }

    .eco-wave i:nth-child(2) {
        animation-delay: 160ms;
        animation-duration: 720ms;
    }

    .eco-wave i:nth-child(3) {
        animation-delay: 320ms;
        animation-duration: 1040ms;
    }

    .eco-wave.paused i {
        animation: none;
        transform: scaleY(0.3);
        opacity: 0.55;
    }

    .eco-progress {
        position: absolute;
        left: 10px;
        right: 10px;
        bottom: 3px;
        height: 1.5px;
        overflow: hidden;
        border-radius: 1px;
        background: var(--border-subtle);
    }

    .eco-progress > span {
        display: block;
        height: 100%;
        width: 100%;
        transform-origin: left center;
        background: var(--accent-color);
        transition: transform 900ms linear;
    }

    @keyframes eco-bar {
        from {
            transform: scaleY(0.25);
            opacity: 0.55;
        }
        to {
            transform: scaleY(1);
            opacity: 1;
        }
    }

    @keyframes eco-in {
        from {
            opacity: 0;
            transform: translate3d(0, 10px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    @media (max-width: 768px) {
        .eco-remote {
            left: 12px;
            right: 12px;
            bottom: calc(var(--mobile-nav-height) + var(--safe-bottom) + 8px);
            width: auto;
            max-width: none;
            gap: 10px;
            padding: 8px 10px;
            border-radius: 12px;
        }

        .eco-remote.with-local {
            bottom: calc(
                var(--mobile-nav-height) + var(--mobile-mini-bar-height) + var(--safe-bottom) + 8px
            );
        }

        /* The phone controls the PC; the device badge and the wave are desktop garnish. */
        .eco-device,
        .eco-wave {
            display: none;
        }

        .eco-ctrl {
            width: 44px;
            height: 44px;
        }

        .eco-ctrl-main {
            background: var(--accent-color);
            color: var(--color-on-accent);
        }

        .eco-title {
            font-size: 13.5px;
        }

        .eco-sub {
            font-size: 12px;
        }

        .eco-progress {
            left: 14px;
            right: 14px;
            bottom: 4px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .eco-remote,
        .eco-wave i {
            animation: none;
        }
    }
</style>
