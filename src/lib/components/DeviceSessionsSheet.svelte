<script lang="ts">
    import {
        ChevronLeft,
        Monitor,
        Pause,
        Play,
        Radio,
        SkipBack,
        SkipForward,
        X,
    } from 'lucide-svelte';
    import { formatDuration, formatTrackArtist } from '../api';
    import { appStore } from '../stores/app.svelte';
    import { deviceSessions } from '../stores/devices.svelte';
    import CoverArt from './CoverArt.svelte';
    import PlayingBars from './PlayingBars.svelte';

    interface Props {
        open: boolean;
        onclose: () => void;
    }

    let { open, onclose }: Props = $props();

    let selected = $state<string[]>([]);
    let starting = $state(false);
    let seeking = $state(false);
    let seekValue = $state(0);
    let now = $state(Date.now());
    let sheetEl = $state<HTMLElement | null>(null);

    const remote = $derived(deviceSessions.remote);
    const localTrack = $derived(appStore.playback.currentTrack);
    const localPlaying = $derived(appStore.playback.isPlaying && !appStore.playback.isPaused);
    const remotePlaying = $derived(Boolean(remote?.isPlaying));
    const paired = $derived(deviceSessions.paired);

    // The mirrored library usually has the same track, so the remote cover travels too.
    const remoteMatch = $derived.by(() => {
        if (!remote?.title) return null;
        const title = remote.title.trim().toLowerCase();
        const artist = remote.artist?.trim().toLowerCase() ?? '';
        return (
            appStore.tracks.find((track) => {
                if ((track.title || track.fileName).trim().toLowerCase() !== title) return false;
                if (!artist) return true;
                const names = (track.artists.length > 0 ? track.artists : track.albumArtists)
                    .join(', ')
                    .toLowerCase();
                return names === artist;
            }) ?? null
        );
    });

    const remoteDuration = $derived(remote?.durationMs ?? 0);
    const remotePosition = $derived.by(() => {
        if (!remote) return 0;
        const drift =
            remotePlaying && deviceSessions.remoteAt > 0
                ? Math.max(0, now - deviceSessions.remoteAt)
                : 0;
        const pos = remote.positionMs + drift;
        return remoteDuration > 0 ? Math.min(pos, remoteDuration) : pos;
    });
    const shownPosition = $derived(seeking ? seekValue : remotePosition);
    const canStart = $derived(
        paired && remote !== null && localTrack !== null && selected.length > 0,
    );

    $effect(() => {
        if (!open) return;
        deviceSessions.startPolling();
        return () => deviceSessions.stopPolling();
    });

    $effect(() => {
        if (!open) return;
        now = Date.now();
        const timer = setInterval(() => {
            now = Date.now();
        }, 1000);
        return () => clearInterval(timer);
    });

    // Closing the sheet is leaving the remote view: restore the paused local session.
    $effect(() => {
        if (!open && deviceSessions.tuning) void deviceSessions.untune();
    });

    $effect(() => {
        if (open) sheetEl?.focus();
        else selected = [];
    });

    $effect(() => {
        if (!open) return;
        const onKey = (event: KeyboardEvent) => {
            if (event.key !== 'Escape') return;
            event.preventDefault();
            event.stopImmediatePropagation();
            void close();
        };
        window.addEventListener('keydown', onKey, true);
        return () => window.removeEventListener('keydown', onKey, true);
    });

    async function close() {
        if (deviceSessions.tuning) await deviceSessions.untune();
        onclose();
    }

    async function tune() {
        const ok = await deviceSessions.tune();
        if (ok) seeking = false;
    }

    function onSeekInput(event: Event) {
        seeking = true;
        seekValue = Number((event.currentTarget as HTMLInputElement).value);
    }

    async function onSeekCommit(event: Event) {
        const value = Number((event.currentTarget as HTMLInputElement).value);
        seeking = false;
        await deviceSessions.seekRemote(value);
    }

    async function start() {
        if (!canStart || starting) return;
        starting = true;
        const ok = await deviceSessions.startResonance(selected);
        starting = false;
        if (ok) selected = [];
    }

    // Escape the Now Playing stacking context so the sheet covers the mobile footer.
    function portal(node: HTMLElement) {
        document.body.appendChild(node);
        return { destroy: () => node.remove() };
    }
</script>

{#if open}
    <div
        class="ds-backdrop"
        role="presentation"
        use:portal
        onclick={() => void close()}
    >
        <div
            class="ds-sheet"
            role="dialog"
            aria-modal="true"
            aria-label="Sesiones y resonancia"
            tabindex="-1"
            bind:this={sheetEl}
            onclick={(event) => event.stopPropagation()}
            onkeydown={(event) => event.stopPropagation()}
        >
            <header class="ds-head">
                <div class="ds-heading">
                    <span class="ds-eyebrow">Sesiones</span>
                    <span class="ds-sub">
                        {paired ? 'Este equipo y tus equipos emparejados' : 'Sesión local'}
                    </span>
                </div>
                <button
                    class="ds-close"
                    aria-label="Cerrar sesiones"
                    onclick={() => void close()}
                >
                    <X size={18} />
                </button>
            </header>

            {#if deviceSessions.tuning}
                <button class="ds-back" onclick={() => void deviceSessions.untune()}>
                    <ChevronLeft size={15} />
                    <span>Sesiones</span>
                </button>

                {#if remote}
                    <div class="ds-now">
                        <CoverArt
                            artworkId={remoteMatch?.artworkId ?? null}
                            alt={remote.album ?? remote.title ?? 'Equipo remoto'}
                            size={72}
                            rounded="md"
                        />
                        <div class="ds-now-meta">
                            <span class="ds-tag is-live">Sintonizando {remote.device}</span>
                            <strong class="ds-now-title truncate" aria-live="polite">
                                {remote.title ?? 'Sin reproducción'}
                            </strong>
                            <span class="ds-now-sub truncate">
                                {remote.artist ?? 'Sin artista'}{#if remote.album}{' · '}{remote.album}{/if}
                            </span>
                        </div>
                    </div>

                    <input
                        class="ds-seek"
                        type="range"
                        min="0"
                        max={Math.max(1, remoteDuration)}
                        value={Math.round(shownPosition)}
                        aria-label="Posición del equipo remoto"
                        oninput={onSeekInput}
                        onchange={(event) => void onSeekCommit(event)}
                    />
                    <div class="ds-times tabular-num">
                        <span>{formatDuration(shownPosition)}</span>
                        <span>{formatDuration(remoteDuration)}</span>
                    </div>

                    <div class="ds-controls">
                        <button
                            class="ds-ctrl"
                            aria-label="Anterior en el equipo"
                            onclick={() => void deviceSessions.remoteControl('previous')}
                        >
                            <SkipBack size={18} />
                        </button>
                        <button
                            class="ds-ctrl ds-ctrl-main"
                            aria-label={remotePlaying ? 'Pausar en el equipo' : 'Reproducir en el equipo'}
                            onclick={() => void deviceSessions.remoteControl('toggle')}
                        >
                            {#if remotePlaying}
                                <Pause size={19} />
                            {:else}
                                <Play size={19} />
                            {/if}
                        </button>
                        <button
                            class="ds-ctrl"
                            aria-label="Siguiente en el equipo"
                            onclick={() => void deviceSessions.remoteControl('next')}
                        >
                            <SkipForward size={18} />
                        </button>
                    </div>

                    <p class="ds-note">Tu sesión quedó en pausa en este equipo.</p>
                    <button class="ds-return" onclick={() => void deviceSessions.untune()}>
                        Volver a mi sesión
                    </button>
                {:else}
                    <p class="ds-hint">El equipo no responde.</p>
                    <button class="ds-return" onclick={() => void deviceSessions.untune()}>
                        Volver a mi sesión
                    </button>
                {/if}
            {:else}
                <ul class="ds-list">
                    <li class="ds-row">
                        <span class="ds-kind"><Monitor size={17} /></span>
                        <CoverArt
                            artworkId={localTrack?.artworkId ?? null}
                            alt={localTrack?.albumTitle ?? localTrack?.title ?? 'Este equipo'}
                            size={38}
                            rounded="sm"
                        />
                        <span class="ds-meta">
                            <span class="ds-name truncate">Este equipo</span>
                            <span class="ds-track truncate">
                                {#if localTrack}
                                    {localTrack.title || localTrack.fileName} · {formatTrackArtist(
                                        localTrack,
                                    )}
                                {:else}
                                    Sin reproducción
                                {/if}
                            </span>
                        </span>
                        <span class="ds-side">
                            {#if localTrack}
                                <PlayingBars paused={!localPlaying} size="sm" />
                            {/if}
                            <span class="ds-tag">Tu sesión</span>
                        </span>
                    </li>

                    {#if paired}
                        <li class="ds-row">
                            <span class="ds-kind"><Monitor size={17} /></span>
                            <CoverArt
                                artworkId={remoteMatch?.artworkId ?? null}
                                alt={remote?.album ?? remote?.title ?? 'Equipo remoto'}
                                size={38}
                                rounded="sm"
                            />
                            <span class="ds-meta">
                                <span class="ds-name truncate">{deviceSessions.remoteName}</span>
                                <span class="ds-track truncate">
                                    {#if remote?.title}
                                        {remote.title} · {remote.artist ?? 'Sin artista'}
                                    {:else}
                                        Sin señal
                                    {/if}
                                </span>
                            </span>
                            <span class="ds-side">
                                {#if remote}
                                    <PlayingBars paused={!remotePlaying} size="sm" />
                                {/if}
                                {#if deviceSessions.resonance}
                                    <span class="ds-tag is-live">En resonancia</span>
                                {:else}
                                    <button
                                        class="ds-tune"
                                        disabled={!remote}
                                        onclick={() => void tune()}
                                    >
                                        Sintonizar
                                    </button>
                                {/if}
                            </span>
                        </li>
                    {/if}
                </ul>

                <section class="ds-res">
                    <div class="ds-res-head">
                        <Radio size={16} />
                        <span>
                            <strong>Resonancia</strong>
                            <span class="ds-res-sub">Misma canción, mismo instante</span>
                        </span>
                    </div>

                    {#if deviceSessions.resonance}
                        <div class="ds-live">
                            <span class="ds-tag is-live">En resonancia</span>
                            <span class="ds-live-text truncate">
                                Este equipo + {deviceSessions.resonance.devices.join(' + ')}
                            </span>
                            <button
                                class="ds-stop"
                                onclick={() => deviceSessions.stopResonance()}
                            >
                                Cerrar
                            </button>
                        </div>
                    {:else if !paired}
                        <p class="ds-hint">
                            No hay otros equipos emparejados. Hazlo en Ajustes → Sincronización.
                        </p>
                    {:else}
                        <label class="ds-check is-host">
                            <input type="checkbox" checked disabled />
                            <span class="ds-check-name">Este equipo</span>
                            <span class="ds-check-note">anfitrión</span>
                        </label>
                        <label class="ds-check">
                            <input
                                type="checkbox"
                                bind:group={selected}
                                value={deviceSessions.remoteName}
                                disabled={!remote}
                            />
                            <span class="ds-check-name">{deviceSessions.remoteName}</span>
                            <span class="ds-check-note">
                                {remote ? 'sigue tu sesión' : 'sin señal'}
                            </span>
                        </label>
                        <button
                            class="ds-start"
                            disabled={!canStart || starting}
                            onclick={() => void start()}
                        >
                            {starting ? 'Iniciando…' : 'Iniciar resonancia'}
                        </button>
                        {#if !localTrack}
                            <p class="ds-hint">Reproduce una canción para iniciar.</p>
                        {:else if selected.length === 0}
                            <p class="ds-hint">Elige al menos un equipo.</p>
                        {/if}
                    {/if}
                </section>
            {/if}
        </div>
    </div>
{/if}

<style>
    .ds-backdrop {
        position: fixed;
        inset: 0;
        z-index: 141;
        display: flex;
        align-items: flex-end;
        justify-content: center;
        background: rgba(0, 0, 0, 0.62);
    }

    .ds-sheet {
        width: 100%;
        max-width: 520px;
        max-height: min(82vh, 680px);
        overflow-y: auto;
        padding: 14px 16px calc(16px + var(--safe-bottom));
        background: var(--bg-primary);
        border: 1px solid var(--border-strong);
        border-bottom: none;
        border-radius: var(--radius-xl) var(--radius-xl) 0 0;
        outline: none;
        animation: ds-up 200ms var(--ease-out-quart) both;
    }

    @media (min-width: 769px) {
        .ds-backdrop {
            align-items: center;
            padding: 24px;
        }

        .ds-sheet {
            border-bottom: 1px solid var(--border-strong);
            border-radius: var(--radius-lg);
            box-shadow: var(--shadow-md);
        }
    }

    @keyframes ds-up {
        from {
            opacity: 0;
            transform: translate3d(0, 14px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .ds-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding-bottom: 10px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .ds-heading {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
    }

    .ds-eyebrow {
        font-family: var(--font-mono);
        font-size: 9.5px;
        font-weight: 600;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .ds-sub {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ds-close {
        width: 36px;
        height: 36px;
        display: grid;
        place-items: center;
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
    }

    .ds-close:hover {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .ds-list {
        display: flex;
        flex-direction: column;
        gap: 6px;
        margin: 10px 0 0;
        padding: 0;
        list-style: none;
    }

    .ds-row {
        display: flex;
        align-items: center;
        gap: 9px;
        min-width: 0;
        padding: 8px;
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-md);
        background: color-mix(in srgb, var(--bg-elevated) 58%, transparent);
    }

    .ds-kind {
        display: grid;
        place-items: center;
        width: 18px;
        flex-shrink: 0;
        color: var(--text-muted);
    }

    .ds-meta {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
        flex: 1;
    }

    .ds-name {
        font-size: 12px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .ds-track {
        font-size: 11.5px;
        color: var(--text-secondary);
    }

    .ds-side {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        flex-shrink: 0;
    }

    .ds-tag {
        padding: 2px 5px;
        border-radius: var(--radius-sm);
        box-shadow: inset 0 0 0 1px var(--border-subtle);
        font-family: var(--font-mono);
        font-size: 8.5px;
        font-weight: 600;
        letter-spacing: 0.05em;
        text-transform: uppercase;
        color: var(--accent-text);
        white-space: nowrap;
    }

    .ds-tag.is-live {
        background: var(--accent-color);
        box-shadow: none;
        color: var(--color-on-accent);
    }

    .ds-tune,
    .ds-stop {
        height: 28px;
        padding: 0 9px;
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-sm);
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: 11px;
        font-weight: 600;
    }

    .ds-tune:hover:not(:disabled),
    .ds-stop:hover {
        border-color: var(--border-strong);
        background: var(--bg-hover);
    }

    .ds-tune:disabled {
        opacity: 0.45;
        cursor: default;
    }

    .ds-res {
        display: flex;
        flex-direction: column;
        gap: 7px;
        margin-top: 12px;
        padding-top: 11px;
        border-top: 1px solid var(--border-subtle);
    }

    .ds-res-head {
        display: flex;
        align-items: flex-start;
        gap: 8px;
        color: var(--text-primary);
    }

    .ds-res-head strong {
        display: block;
        font-size: 12.5px;
        font-weight: 600;
    }

    .ds-res-sub {
        display: block;
        font-size: 11px;
        color: var(--text-muted);
    }

    .ds-check {
        display: flex;
        align-items: center;
        gap: 8px;
        min-height: 32px;
        padding: 0 4px;
        font-size: 12.5px;
        color: var(--text-primary);
        cursor: pointer;
    }

    .ds-check input {
        width: 16px;
        height: 16px;
        accent-color: var(--accent-color);
        flex-shrink: 0;
    }

    .ds-check.is-host {
        cursor: default;
        opacity: 0.72;
    }

    .ds-check-name {
        font-weight: 500;
    }

    .ds-check-note {
        margin-left: auto;
        font-size: 11px;
        color: var(--text-muted);
    }

    .ds-start,
    .ds-return {
        width: 100%;
        height: 38px;
        border-radius: var(--radius-md);
        font-size: 12.5px;
        font-weight: 600;
    }

    .ds-start {
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ds-start:disabled {
        opacity: 0.45;
        cursor: default;
    }

    .ds-return {
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        color: var(--text-primary);
    }

    .ds-hint {
        margin: 0;
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ds-live {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        padding: 7px 8px;
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-md);
        background: color-mix(in srgb, var(--accent-color) 8%, transparent);
    }

    .ds-live-text {
        flex: 1;
        min-width: 0;
        font-size: 11.5px;
        color: var(--text-primary);
    }

    .ds-back {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        height: 34px;
        margin: 8px 0 0 -4px;
        padding: 0 8px 0 4px;
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
        font-size: 11.5px;
        font-weight: 500;
    }

    .ds-back:hover {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .ds-now {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
        padding: 10px 0 8px;
    }

    .ds-now-meta {
        display: flex;
        flex-direction: column;
        gap: 3px;
        min-width: 0;
    }

    .ds-now-title {
        font-size: 16px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .ds-now-sub {
        font-size: 12px;
        color: var(--text-secondary);
    }

    .ds-seek {
        width: 100%;
        height: 20px;
        margin: 2px 0 0;
        appearance: none;
        background: transparent;
        cursor: pointer;
    }

    .ds-seek::-webkit-slider-runnable-track {
        height: 3px;
        border-radius: 1px;
        background: color-mix(in srgb, var(--text-primary) 16%, transparent);
    }

    .ds-seek::-webkit-slider-thumb {
        appearance: none;
        width: 10px;
        height: 10px;
        margin-top: -3.5px;
        border-radius: 2px;
        background: var(--accent-color);
    }

    .ds-seek::-moz-range-track {
        height: 3px;
        border-radius: 1px;
        background: color-mix(in srgb, var(--text-primary) 16%, transparent);
    }

    .ds-seek::-moz-range-thumb {
        width: 10px;
        height: 10px;
        border: none;
        border-radius: 2px;
        background: var(--accent-color);
    }

    .ds-times {
        display: flex;
        justify-content: space-between;
        font-size: 10.5px;
        color: var(--text-muted);
    }

    .ds-controls {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 14px;
        padding: 8px 0 10px;
    }

    .ds-ctrl {
        display: grid;
        place-items: center;
        width: 38px;
        height: 38px;
        border-radius: var(--radius-md);
        color: var(--text-secondary);
    }

    .ds-ctrl:hover {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .ds-ctrl-main {
        width: 46px;
        height: 46px;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ds-ctrl-main:hover {
        color: var(--color-on-accent);
        background: var(--accent-color);
    }

    .ds-note {
        margin: 0 0 10px;
        font-size: 11.5px;
        color: var(--text-muted);
        text-align: center;
    }

    @media (prefers-reduced-motion: reduce) {
        .ds-sheet {
            animation: none;
        }
    }
</style>
