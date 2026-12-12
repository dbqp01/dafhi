<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { Slider, Tooltip } from 'bits-ui';
    import {
        Heart,
        ListOrdered,
        Moon,
        Repeat,
        Repeat1,
        Shuffle,
        SkipBack,
        SkipForward,
        SlidersHorizontal,
        UserRound,
        Volume1,
        Volume2,
        VolumeX,
    } from 'lucide-svelte';
    import {
        formatCompactTrackArtist,
        formatCompactTrackTitle,
        formatDuration,
        formatTrackArtist,
    } from '../api';
    import PlayGlyph from './PlayGlyph.svelte';
    import { appStore } from '../stores/app.svelte';
    import { mobileViewport } from '../mobile.svelte';
    import CoverArt from './CoverArt.svelte';
    import SleepTimerMenu from './SleepTimerMenu.svelte';
    import WavyProgressBar from './WavyProgressBar.svelte';

    interface Props {
        mode?: 'collection' | 'now-playing';
    }

    let { mode = 'collection' }: Props = $props();

    let track = $derived(appStore.playback.currentTrack);
    let coverBtnEl = $state<HTMLButtonElement | null>(null);
    let isPlaying = $derived(appStore.playback.isPlaying && !appStore.playback.isPaused);
    let volume = $derived(appStore.playback.volume);
    let progressRatio = $derived(
        appStore.playback.durationMs > 0
            ? Math.max(0, Math.min(1, appStore.playback.positionMs / appStore.playback.durationMs))
            : 0,
    );
    let positionSecMs = $derived(Math.floor(appStore.playback.positionMs / 1000) * 1000);
    let artistNames = $derived(
        track ? (track.artists.length > 0 ? track.artists : track.albumArtists) : [],
    );
    // The manual skip follows the queue order; mirror it for the button's tooltip.
    let nextUpTrack = $derived.by(() => {
        const { queue, queueIndex, loopMode } = appStore.playback;
        if (queueIndex === null || queue.length === 0) return null;
        if (loopMode === 'one') return queue[queueIndex] ?? null;
        const next = queueIndex + 1;
        if (next < queue.length) return queue[next];
        return loopMode === 'all' ? queue[0] : null;
    });
    // Amplified playback RMS for the play button's live halo.
    let playEnergy = $derived.by(() => {
        if (!isPlaying) return 0;
        const level = appStore.playback.level;
        return Number.isFinite(level) ? Math.max(0, Math.min(1, level * 2.6)) : 0;
    });

    // Wheel over the volume cluster nudges the volume; small deltas accumulate so
    // trackpads move smoothly and a mouse notch moves ~5%. Shift = fine step.
    let volumeWheelAccum = 0;
    let volumePersistTimer: ReturnType<typeof setTimeout> | undefined;
    let volumeBadgeTimer: ReturnType<typeof setTimeout> | undefined;
    let volumeBadgeVisible = $state(false);

    function onVolumeWheel(e: WheelEvent) {
        if (e.ctrlKey || e.metaKey) return; // trackpad pinch-zoom
        // Windows WebView2 turns Shift+wheel into a horizontal delta.
        const raw = e.deltaY !== 0 ? e.deltaY : e.shiftKey ? e.deltaX : 0;
        const pixels = raw * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 100 : 1);
        if (pixels === 0) return;
        e.preventDefault();

        if (volumeWheelAccum !== 0 && Math.sign(pixels) !== Math.sign(volumeWheelAccum)) {
            volumeWheelAccum = 0;
        }
        volumeWheelAccum += pixels;
        const notches = Math.trunc(volumeWheelAccum / 50);
        if (notches === 0) return;
        volumeWheelAccum -= notches * 50;

        const step = (e.shiftKey ? 0.005 : 0.025) * notches;
        appStore.setVolumeLive(appStore.playback.volume - step);

        volumeBadgeVisible = true;
        clearTimeout(volumeBadgeTimer);
        volumeBadgeTimer = setTimeout(() => (volumeBadgeVisible = false), 900);

        clearTimeout(volumePersistTimer);
        volumePersistTimer = setTimeout(() => void appStore.setVolume(appStore.playback.volume), 300);
    }

    onDestroy(() => {
        clearTimeout(volumePersistTimer);
        clearTimeout(volumeBadgeTimer);
    });

    onMount(() => {
        // Reverse flight: leaving Now Playing, the footer cover drops and shrinks
        // from the hero cover's last position into its slot (transform only).
        const from = appStore.coverReturnRect;
        appStore.coverReturnRect = null;
        const el = coverBtnEl;
        if (!from || !el || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
        const to = el.getBoundingClientRect();
        if (to.width < 1 || from.width < 1) return;
        const scale = from.width / to.width;
        if (scale < 1.05) return;
        const dx = from.left + from.width / 2 - (to.left + to.width / 2);
        const dy = from.top + from.height / 2 - (to.top + to.height / 2);
        el.animate(
            [
                {
                    transform: `translate3d(${dx.toFixed(1)}px, ${dy.toFixed(1)}px, 0) scale(${scale.toFixed(4)})`,
                },
                { transform: 'translate3d(0, 0, 0) scale(1)' },
            ],
            { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
        );
    });
</script>

<footer
    class="playback-pane"
    class:translucent={mode === 'now-playing'}
    class:mode-collection={mode === 'collection'}
    class:mode-np={mode === 'now-playing'}
    class:has-track={Boolean(track)}
>
    {#if mode === 'collection' && track}
        <div
            class="pane-bloom"
            style="--bar-energy: {playEnergy.toFixed(3)};"
            aria-hidden="true"
        ></div>
    {/if}
    {#if mode === 'collection' && track && mobileViewport.current}
        <!-- Mobile mini bar (<= 768px only); hidden until something plays. -->
        <div class="mobile-mini-strip">
            <button
                class="mini-strip-main"
                aria-label={`Abrir reproducción: ${formatCompactTrackTitle(track.title, track.fileName)}, ${formatCompactTrackArtist(track)}`}
                onclick={() => appStore.openNowPlaying()}
            >
                <div class="mini-cover">
                    <CoverArt
                        artworkId={track?.artworkId ?? null}
                        alt={track?.albumTitle || track?.title || 'Nada en reproducción'}
                        size={44}
                        rounded="sm"
                    />
                </div>
                <div class="mini-meta">
                    <div class="mini-title truncate">
                        {track ? formatCompactTrackTitle(track.title, track.fileName) : 'Nada en reproducción'}
                    </div>
                    <div class="mini-artist truncate">
                        {track ? formatCompactTrackArtist(track) : 'Toca una canción para reproducirla'}
                    </div>
                </div>
            </button>
            <div class="mini-controls">
                <button
                    class="mini-ctrl-btn primary"
                    aria-label={isPlaying ? 'Pausar' : 'Reproducir'}
                    disabled={!track}
                    onclick={() => void appStore.togglePlayPause()}
                >
                    <PlayGlyph playing={isPlaying} size={22} />
                </button>
                <button
                    class="mini-ctrl-btn"
                    aria-label="Siguiente"
                    disabled={!track}
                    onclick={() => void appStore.nextTrack(true)}
                >
                    <SkipForward size={23} fill="currentColor" />
                </button>
            </div>
            <div class="mini-progress-track" aria-hidden="true">
                <div class="mini-progress-fill" style="transform: scaleX({progressRatio});"></div>
            </div>
        </div>
    {/if}

    {#if mode === 'now-playing' || !mobileViewport.current}
    <div class="controls-row">
        <!-- Left zone -->
        <div class="zone-left">
            {#if track}
                <button
                    class="cover-btn"
                    bind:this={coverBtnEl}
                    aria-label="Abrir reproducción"
                    onclick={(e) => {
                        // Flight origin for the hero cover's rise-and-grow entrance.
                        if (appStore.activeSection !== 'now-playing') {
                            appStore.coverFlipOrigin = (
                                e.currentTarget as HTMLElement
                            ).getBoundingClientRect();
                        }
                        appStore.openNowPlaying();
                    }}
                >
                    {#key track.id}
                        <div class="cover-crossfade-slot" class:dp-cover-crossfade={!appStore.viewTransitionActive}>
                            <CoverArt
                                artworkId={track.artworkId}
                                alt={track.albumTitle || track.title}
                                size={60}
                                rounded="sm"
                            />
                        </div>
                    {/key}
                </button>
                {#key track.id}
                <div class="track-meta meta-swap">
                    <button
                        class="track-title truncate"
                        onclick={() => {
                            // Opening from the title rides the neighbouring cover.
                            if (appStore.activeSection !== 'now-playing') {
                                const rect = coverBtnEl?.getBoundingClientRect();
                                if (rect) appStore.coverFlipOrigin = rect;
                            }
                            appStore.openNowPlaying();
                        }}
                    >
                        {track.title || track.fileName}
                    </button>
                    <div class="track-artist truncate">
                        {#if artistNames.length > 0}
                            {#each artistNames as name, i (name)}
                                <button class="artist-link" onclick={() => appStore.goToArtist(name)}
                                    >{name}</button
                                >{i < artistNames.length - 1 ? ', ' : ''}
                            {/each}
                        {:else}
                            {formatTrackArtist(track)}
                        {/if}
                    </div>
                </div>
                {/key}

                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="icon-btn love-btn {appStore.trackLove(track) === 1 ? 'loved' : ''}"
                        aria-label={appStore.trackLove(track) === 1 ? 'Quitar de Me gusta' : 'Me gusta'}
                        onclick={() => void appStore.toggleTrackLove(track)}
                    >
                        <Heart size={16} fill={appStore.trackLove(track) === 1 ? 'currentColor' : 'none'} />
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            {appStore.trackLove(track) === 1 ? 'Quitar de Me gusta' : 'Me gusta'}
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>
            {:else}
                <div class="idle-info">
                    <CoverArt artworkId={null} size={52} rounded="sm" />
                    <div class="track-meta">
                        <div class="track-title muted">Nada en reproducción</div>
                        <div class="track-artist">Elige una canción</div>
                    </div>
                </div>
            {/if}
        </div>

        <!-- Center zone: transport above, seek row below -->
        <div class="zone-center">
            <div class="transport">
                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="ctrl-btn toggle {appStore.playback.isShuffled ? 'active' : ''}"
                        aria-label="Aleatorio"
                        aria-pressed={appStore.playback.isShuffled}
                        onclick={() => appStore.toggleShuffle()}
                    >
                        <Shuffle size={mode === 'now-playing' ? 23 : 16} />
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            Aleatorio
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>

                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="ctrl-btn skip-btn"
                        aria-label="Anterior"
                        disabled={!track}
                        onclick={() => void appStore.prevTrack()}
                    >
                        <SkipBack size={mode === 'now-playing' ? 30 : 18} fill="currentColor" />
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            Anterior (Ctrl+←)
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>

                <button
                    class="play-btn accent-transition"
                    class:playing={isPlaying}
                    style="--play-energy: {playEnergy.toFixed(3)};"
                    aria-label={isPlaying ? 'Pausar' : 'Reproducir'}
                    disabled={!track}
                    onclick={() => void appStore.togglePlayPause()}
                >
                    <PlayGlyph playing={isPlaying} size={mode === 'now-playing' ? 31 : 20} />
                </button>

                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="ctrl-btn skip-btn"
                        aria-label="Siguiente"
                        disabled={!track}
                        onclick={() => void appStore.nextTrack(true)}
                    >
                        <SkipForward size={mode === 'now-playing' ? 30 : 18} fill="currentColor" />
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip skip-tip" side="top" sideOffset={8}>
                            <span>Siguiente (Ctrl+→)</span>
                            {#if nextUpTrack}
                                <span class="skip-tip-title"
                                    >{formatCompactTrackTitle(nextUpTrack.title, nextUpTrack.fileName)}</span
                                >
                            {/if}
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>

                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="ctrl-btn toggle {appStore.playback.loopMode !== 'none' ? 'active' : ''}"
                        aria-label={appStore.playback.loopMode === 'none'
                            ? 'Repetir: desactivado'
                            : appStore.playback.loopMode === 'one'
                              ? 'Repetir: una canción'
                              : 'Repetir: todo'}
                        onclick={() => appStore.cycleLoopMode()}
                    >
                        {#if appStore.playback.loopMode === 'one'}
                            <Repeat1 size={mode === 'now-playing' ? 23 : 16} />
                        {:else}
                            <Repeat size={mode === 'now-playing' ? 23 : 16} />
                        {/if}
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            Repetir: {appStore.playback.loopMode === 'none' ? 'no' : appStore.playback.loopMode === 'one' ? 'una' : 'todo'}
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>
            </div>

            <div class="seek-row tabular-num">
                <span class="time-pos">{formatDuration(positionSecMs)}</span>
                <div class="seek-wave">
                    <WavyProgressBar
                        positionMs={appStore.playback.positionMs}
                        durationMs={appStore.playback.durationMs}
                        level={appStore.playback.level}
                        {isPlaying}
                        onSeek={(ms) => void appStore.seek(ms)}
                    />
                </div>
                <span class="time-dur">{formatDuration(appStore.playback.durationMs)}</span>
            </div>
        </div>

        <!-- Right zone: Sleep Timer / EQ / Queue / Volume -->
        <div class="zone-right">
            <!-- Sleep Timer dropdown -->
            <SleepTimerMenu side="top" />

            <!-- 10-Band EQ button -->
            <Tooltip.Root>
                <Tooltip.Trigger
                    class="icon-btn {appStore.eqModalOpen || appStore.equalizer.enabled ? 'active' : ''}"
                    aria-label="Ecualizador"
                    onclick={() => {
                        appStore.eqModalOpen = !appStore.eqModalOpen;
                    }}
                >
                    <SlidersHorizontal size={17} />
                </Tooltip.Trigger>
                <Tooltip.Portal>
                    <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                        Ecualizador (E)
                    </Tooltip.Content>
                </Tooltip.Portal>
            </Tooltip.Root>

            <!-- Now Playing already shows the same list in its "A continuación" tab. -->
            {#if mode !== 'now-playing'}
                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="icon-btn {appStore.queueDrawerOpen ? 'active' : ''}"
                        aria-label="A continuación"
                        onclick={() => {
                            appStore.queueDrawerOpen = !appStore.queueDrawerOpen;
                        }}
                    >
                        <ListOrdered size={17} />
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            A continuación
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>
            {/if}

            <!-- Outside the volume cluster: the wheel over the volume must not toggle this. -->
            <Tooltip.Root>
                <Tooltip.Trigger
                    class="icon-btn {appStore.ambientMode ? 'active' : ''}"
                    aria-label="Modo ambiente"
                    aria-pressed={appStore.ambientMode}
                    onclick={() => appStore.toggleAmbientMode()}
                >
                    <Moon size={17} />
                </Tooltip.Trigger>
                <Tooltip.Portal>
                    <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                        {appStore.ambientMode ? 'Desactivar modo ambiente' : 'Modo ambiente'}
                    </Tooltip.Content>
                </Tooltip.Portal>
            </Tooltip.Root>

            <div class="volume-wrap" onwheel={onVolumeWheel}>
                <Tooltip.Root>
                    <Tooltip.Trigger
                        class="icon-btn"
                        aria-label="Silenciar"
                        onclick={() => void appStore.toggleMute()}
                    >
                        {#if appStore.playback.isMuted || volume === 0}
                            <VolumeX size={17} />
                        {:else if volume < 0.5}
                            <Volume1 size={17} />
                        {:else}
                            <Volume2 size={17} />
                        {/if}
                    </Tooltip.Trigger>
                    <Tooltip.Portal>
                        <Tooltip.Content class="ciacco-tooltip" side="top" sideOffset={8}>
                            {appStore.playback.isMuted || volume === 0
                                ? 'Activar sonido (M)'
                                : `Volumen ${Math.round(volume * 100)}% (M)`}
                        </Tooltip.Content>
                    </Tooltip.Portal>
                </Tooltip.Root>

                <Slider.Root
                    type="single"
                    class="vol-slider-root"
                    min={0}
                    max={1}
                    step={0.01}
                    value={volume}
                    onValueChange={(v) => appStore.setVolumeFromSlider(v)}
                    onValueCommit={(v) => void appStore.setVolume(v)}
                >
                    {#snippet children()}
                        <span class="vol-track">
                            <Slider.Range class="vol-range" />
                        </span>
                        <Slider.Thumb index={0} class="vol-thumb" aria-label="Volumen" />
                    {/snippet}
                </Slider.Root>

                {#if volumeBadgeVisible}
                    <span class="vol-badge tabular-num" aria-hidden="true">{Math.round(volume * 100)}%</span>
                {/if}
            </div>
        </div>
    </div>
    {/if}
</footer>

<style>
    .playback-pane {
        height: var(--footer-height);
        display: flex;
        flex-direction: column;
        /* Glass over the live ambient bloom; the cover colour flows continuously
           behind the footer. */
        background: var(--surface-bar);
        box-shadow: var(--bar-shadow);
        flex-shrink: 0;
        position: relative;
        z-index: 30;
    }

    /* Blur re-samples the animated bloom every frame. Desktop keeps the glass; touch
       gets a near-opaque footer instead, where the WebView can least afford it. */
    @media (hover: hover) and (pointer: fine) {
        .playback-pane {
            backdrop-filter: blur(22px) saturate(1.15);
        }
    }

    @media (hover: none) {
        .playback-pane {
            background: color-mix(in srgb, var(--bg-footer) 94%, transparent);
        }
    }

    /* In Now Playing the footer sits inline on the view's own backdrop; any fill
       or blur here would draw a glass card around the controls. */
    .playback-pane.mode-np {
        background: transparent;
        backdrop-filter: none;
    }

    /* Subtle top hairline gradient highlight for the desktop glass-deck feel */
    .playback-pane.mode-collection::before {
        content: '';
        position: absolute;
        top: 0;
        left: 0;
        right: 0;
        height: 1px;
        background: var(--bar-border);
        pointer-events: none;
        z-index: 2;
    }

    /* Soft ambient color blooms from the current track's palette; GPU opacity breathes with --bar-energy. */
    .pane-bloom {
        position: absolute;
        inset: 0;
        overflow: hidden;
        pointer-events: none;
        opacity: calc(0.32 + var(--bar-energy, 0) * 0.28);
        background:
            radial-gradient(36% 180% at 14% 55%, var(--bloom-low), transparent 72%),
            radial-gradient(34% 170% at 50% 45%, var(--bloom-mid), transparent 74%),
            radial-gradient(36% 180% at 86% 60%, var(--bloom-high), transparent 72%),
            radial-gradient(50% 150% at 32% 50%, var(--ambient-2), transparent 76%);
        transition: opacity 160ms linear;
        will-change: opacity;
    }

    :global(:root[data-theme='light']) .pane-bloom {
        opacity: calc(0.09 + var(--bar-energy, 0) * 0.11);
    }

    @media (prefers-reduced-motion: reduce) {
        .pane-bloom {
            opacity: 0.42;
            transition: none;
        }

        :global(:root[data-theme='light']) .pane-bloom {
            opacity: 0.22;
        }
    }

    @media (max-width: 768px) {
        .pane-bloom,
        .playback-pane.mode-collection::before {
            display: none;
        }
    }

    .controls-row {
        position: relative;
        z-index: 1;
        flex: 1;
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(320px, 560px) minmax(0, 1fr);
        align-items: center;
        padding: 0 18px 0 10px;
        gap: 20px;
        min-height: 0;
    }

    /* ---------- Left zone ---------- */
    .zone-left {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
    }





    .cover-btn {
        flex-shrink: 0;
        border-radius: var(--cover-radius-sm);
        box-shadow: var(--picture-shadow);
        transition: transform var(--dur-fast) var(--ease-out-quart);
    }

    @media (hover: hover) {
        .cover-btn:hover {
            transform: scale(1.04);
        }
    }

    .cover-btn:active {
        transform: scale(0.96);
    }

    .cover-crossfade-slot {
        width: 60px;
        height: 60px;
    }

    .idle-info {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 4px;
        opacity: 0.72;
    }

    .track-meta {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        min-width: 0;
        gap: 2px;
    }

    /* New track: the text rises with the cover crossfade instead of swapping hard. */
    .meta-swap {
        animation: dp-view-enter 210ms var(--ease-out-quart) both;
    }

    .track-title {
        max-width: 100%;
        font-size: 15px;
        font-weight: 600;
        color: var(--text-primary);
        text-align: left;
    }

    button.track-title:hover {
        text-decoration: underline;
        text-underline-offset: 3px;
    }

    .track-title.muted {
        color: var(--text-secondary);
        font-weight: 400;
    }

    .track-artist {
        max-width: 100%;
        font-size: 13.5px;
        color: var(--text-secondary);
    }

    .artist-link {
        color: inherit;
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .artist-link:hover {
        color: var(--text-primary);
        text-decoration: underline;
        text-underline-offset: 3px;
    }

    /* ---------- Center zone ---------- */
    .zone-center {
        display: flex;
        flex-direction: column;
        align-items: stretch;
        gap: 4px;
        min-width: 0;
    }

    .transport {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 14px;
    }

    .zone-center :global(.ctrl-btn) {
        position: relative;
        width: 36px;
        height: 36px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    @media (hover: hover) {
        .zone-center :global(.ctrl-btn:hover) {
            background: var(--bg-hover);
            color: var(--text-primary);
        }
    }

    .zone-center :global(.ctrl-btn:active:not(:disabled)) {
        transform: scale(0.92);
    }

    .zone-center :global(.ctrl-btn.active) {
        color: var(--accent-text);
    }

    /* Active underline for shuffle / repeat */
    .zone-center :global(.ctrl-btn.toggle::after) {
        content: '';
        position: absolute;
        left: 50%;
        bottom: 2px;
        width: 12px;
        height: 2px;
        margin-left: -6px;
        border-radius: 999px;
        background: var(--accent-color);
        transform: scaleX(0);
        opacity: 0;
        transition:
            transform var(--dur-fast) var(--ease-out-quart),
            opacity var(--dur-fast) var(--ease-out-quart);
    }

    .zone-center :global(.ctrl-btn.toggle.active::after) {
        transform: scaleX(1);
        opacity: 1;
    }

    .play-btn {
        width: 40px;
        height: 40px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        position: relative;
        isolation: isolate;
        background: var(--accent-color);
        color: var(--color-on-accent);
        box-shadow:
            0 0 0 1px color-mix(in srgb, var(--accent-color) 32%, transparent),
            var(--shadow-sm);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    /* Live halo on a GPU-composited layer (opacity + transform only, no 18 Hz box-shadow repaint). */
    .play-btn::before {
        content: '';
        position: absolute;
        inset: -12px;
        z-index: -1;
        border-radius: 50%;
        pointer-events: none;
        background: radial-gradient(
            circle,
            color-mix(in srgb, var(--accent-color) 52%, transparent) 0%,
            color-mix(in srgb, var(--accent-color) 18%, transparent) 46%,
            transparent 72%
        );
        opacity: calc(0.45 + var(--play-energy, 0) * 0.55);
        transform: translate3d(0, 4px, 0) scale(calc(0.82 + var(--play-energy, 0) * 0.48));
        transition:
            opacity 120ms linear,
            transform 120ms linear;
        will-change: transform, opacity;
    }

    /* Light ground: tighten the halo so live energy reads as a shadow, not smoke. */
    :global(:root[data-theme='light']) .play-btn::before {
        inset: -8px;
        opacity: calc(0.28 + var(--play-energy, 0) * 0.36);
        transform: translate3d(0, 3px, 0) scale(calc(0.84 + var(--play-energy, 0) * 0.34));
    }

    :global(:root[data-theme='light']) .play-btn.playing::after {
        border-color: color-mix(in srgb, var(--accent-color) 42%, transparent);
    }

    .play-btn.playing::after {
        content: '';
        position: absolute;
        inset: -1px;
        border-radius: 50%;
        border: 1.5px solid color-mix(in srgb, var(--accent-color) 60%, transparent);
        pointer-events: none;
        animation: play-ring 2.8s var(--ease-out-soft) infinite;
    }

    @keyframes play-ring {
        0% {
            transform: scale(1);
            opacity: 0.7;
        }
        65%,
        100% {
            transform: scale(1.5);
            opacity: 0;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .play-btn.playing::after {
            animation: none;
            opacity: 0;
        }
    }

    @media (hover: hover) {
        .play-btn:hover {
            background: var(--accent-color-hover);
            transform: scale(1.06);
        }
    }

    .play-btn:active:not(:disabled) {
        transform: scale(0.92);
        background: var(--accent-color-hover);
    }

    .play-btn:disabled,
    .zone-center :global(.ctrl-btn:disabled),
    .mini-ctrl-btn:disabled {
        opacity: 0.45;
        cursor: not-allowed;
        box-shadow: none;
    }

    .play-btn:disabled:hover,
    .play-btn:disabled:active {
        background: var(--accent-color);
        transform: none;
    }

    .zone-center :global(.ctrl-btn:disabled:hover) {
        background: none;
        color: var(--text-secondary);
    }

    .seek-row {
        display: grid;
        grid-template-columns: 40px minmax(0, 1fr) 40px;
        grid-template-areas: 'pos wave dur';
        align-items: center;
        gap: 10px;
        font-size: 12px;
        color: var(--text-secondary);
    }

    .time-pos {
        grid-area: pos;
        text-align: right;
    }

    .time-dur {
        grid-area: dur;
        color: var(--text-muted);
    }

    .seek-wave {
        grid-area: wave;
        min-width: 0;
    }

    /* The wave is flush-top by default; here it sits inline between the time labels */
    .seek-wave :global(.wavy-flush) {
        margin: 0;
    }

    /* ---------- Right zone ---------- */
    .zone-right {
        display: flex;
        align-items: center;
        justify-content: flex-end;
        gap: 6px;
    }

    /* Tooltip lives in a portal, so these rules are global: one line, clipped title. */
    :global(.skip-tip) {
        display: inline-flex;
        align-items: baseline;
        gap: 7px;
        max-width: min(320px, 60vw);
    }

    :global(.skip-tip-title) {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--text-secondary);
    }

    .playback-pane :global(.icon-btn) {
        width: 36px;
        height: 36px;
        border-radius: var(--radius-sm);
        display: grid;
        place-items: center;
        color: var(--text-secondary);
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    @media (hover: hover) {
        .playback-pane :global(.icon-btn:hover) {
            background: var(--bg-hover);
            color: var(--text-primary);
        }
    }

    .playback-pane :global(.icon-btn:active:not(:disabled)) {
        transform: scale(0.92);
    }

    .playback-pane :global(.icon-btn.active) {
        color: var(--accent-text);
        background: var(--accent-soft);
    }

    .playback-pane :global(.love-btn) {
        flex-shrink: 0;
    }

    .playback-pane :global(.love-btn.loved) {
        color: var(--color-love);
        background: none;
    }

    .volume-wrap {
        position: relative;
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .vol-badge {
        position: absolute;
        bottom: calc(100% + 10px);
        left: 50%;
        transform: translateX(-50%);
        padding: 4px 8px;
        border-radius: 6px;
        font-size: 11.5px;
        font-weight: 600;
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
        pointer-events: none;
        color: var(--text-primary);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle);
        box-shadow: var(--shadow-md);
    }

    .volume-wrap :global(.vol-slider-root) {
        position: relative;
        display: flex;
        align-items: center;
        width: 96px;
        height: 20px;
        touch-action: none;
        cursor: pointer;
    }

    .vol-track {
        position: relative;
        flex: 1;
        height: 4px;
        border-radius: 999px;
        background: var(--border-strong);
        overflow: hidden;
    }

    .volume-wrap :global(.vol-range) {
        position: absolute;
        height: 100%;
        background: var(--accent-color);
        border-radius: 999px;
    }

    .volume-wrap :global(.vol-thumb) {
        display: block;
        width: 12px;
        height: 12px;
        border-radius: 50%;
        background: var(--accent-color);
        box-shadow: var(--shadow-sm);
        transform: scale(0.7);
        opacity: 0;
        transition:
            transform 120ms var(--ease-out-quart),
            opacity 120ms var(--ease-out-quart);
    }

    .volume-wrap:hover :global(.vol-thumb),
    .volume-wrap :global(.vol-thumb:focus-visible),
    .volume-wrap :global(.vol-thumb[data-active]) {
        transform: scale(1);
        opacity: 1;
    }

    .mobile-mini-strip {
        display: none;
    }

    @media (max-width: 1080px) {
        .controls-row {
            grid-template-columns: minmax(0, 1fr) minmax(260px, 420px) auto;
            gap: 14px;
        }

        .volume-wrap :global(.vol-slider-root) {
            width: 72px;
        }
    }

    @media (max-width: 768px) {
        /* Docked mini player: it sits on the nav instead of floating over the page. */
        .playback-pane.mode-collection {
            height: var(--mobile-mini-bar-height);
            padding: 0 12px;
            background: var(--bg-footer);
            border-top: 1px solid var(--border-subtle);
        }

        .playback-pane.mode-collection .controls-row {
            display: none;
        }

        /* Nothing playing: no empty strip above the bottom nav. */
        .playback-pane.mode-collection:not(.has-track) {
            display: none;
        }

        .playback-pane.mode-collection .mobile-mini-strip {
            display: flex;
            align-items: center;
            height: 100%;
            width: 100%;
            position: relative;
            overflow: hidden;
            gap: 10px;
            padding: 0;
            background: transparent;
            /* The strip only mounts on the first play; it rises into place once. */
            animation: dp-sheet-up 220ms var(--ease-out-quart) both;
        }

        .mini-strip-main:focus-visible,
        .mini-ctrl-btn:focus-visible {
            outline: 2px solid var(--accent-ring);
            outline-offset: 2px;
        }

        .mini-strip-main {
            border-radius: 10px;
        }

        .mini-progress-track {
            position: absolute;
            left: 0;
            right: 0;
            bottom: 0;
            height: 2.5px;
            background: color-mix(in srgb, var(--text-primary) 12%, transparent);
            overflow: hidden;
            pointer-events: none;
        }

        .mini-progress-fill {
            width: 100%;
            height: 100%;
            background: var(--accent-color);
            transform-origin: left center;
            will-change: transform;
        }

        .mini-strip-main {
            flex: 1;
            min-width: 0;
            height: 100%;
            display: flex;
            align-items: center;
            gap: 12px;
            text-align: left;
            padding: 4px 4px 4px 0;
        }

        .mini-strip-main:active .mini-cover {
            transform: scale(0.93);
        }

        .mini-cover {
            width: 44px;
            height: 44px;
            flex-shrink: 0;
            border-radius: var(--cover-radius-md);
            overflow: hidden;
            box-shadow: var(--picture-shadow);
            transition: transform var(--dur-fast) var(--ease-spring);
        }

        .mini-meta {
            flex: 1;
            min-width: 0;
            display: flex;
            flex-direction: column;
            gap: 2px;
        }

        .mini-title {
            font-size: 14px;
            font-weight: 600;
            line-height: 1.25;
            color: var(--text-primary);
        }

        .mini-artist {
            font-size: 12.5px;
            line-height: 1.25;
            color: var(--text-secondary);
        }

        .mini-controls {
            display: flex;
            align-items: center;
            gap: 4px;
            flex-shrink: 0;
        }

        .mini-ctrl-btn {
            position: relative;
            width: 44px;
            height: 44px;
            border-radius: 50%;
            display: grid;
            place-items: center;
            color: var(--text-primary);
            transition:
                transform var(--dur-fast) var(--ease-spring),
                background-color var(--dur-fast) var(--ease-out-quart);
        }

        .mini-ctrl-btn.primary {
            background: var(--accent-color);
            color: var(--color-on-accent);
        }

        .mini-ctrl-btn:active:not(:disabled) {
            transform: scale(0.86);
        }

        /* Now Playing mode: spacious, responsive thumb-friendly transport bar (no gray circles) */
        .playback-pane.mode-np {
            height: auto;
            padding: 4px 0 calc(8px + var(--safe-bottom));
            background: transparent;
        }

        .playback-pane.mode-np .controls-row {
            display: flex;
            justify-content: center;
            padding: 0;
        }

        .playback-pane.mode-np .zone-left,
        .playback-pane.mode-np .zone-right {
            display: none;
        }

        .playback-pane.mode-np .zone-center {
            width: 100%;
            gap: 10px;
        }

        /* Seek row on top, times under the bar's ends */
        .playback-pane.mode-np .seek-row {
            order: -1;
            grid-template-columns: 1fr 1fr;
            grid-template-areas:
                'wave wave'
                'pos dur';
            row-gap: 4px;
            padding: 0 2px;
        }

        .playback-pane.mode-np .time-pos {
            text-align: left;
        }

        .playback-pane.mode-np .time-dur {
            text-align: right;
        }

        .playback-pane.mode-np .transport {
            width: 100%;
            max-width: 420px;
            margin: 0 auto;
            justify-content: space-between;
            gap: clamp(4px, 2vw, 14px);
        }

        .playback-pane.mode-np .zone-center :global(.ctrl-btn) {
            width: clamp(46px, 12.5vw, 54px);
            height: clamp(46px, 12.5vw, 54px);
            background: transparent;
            color: var(--text-secondary);
        }

        .playback-pane.mode-np .zone-center :global(.ctrl-btn.skip-btn) {
            width: clamp(52px, 14.5vw, 62px);
            height: clamp(52px, 14.5vw, 62px);
            color: var(--text-primary);
        }

        .playback-pane.mode-np .zone-center :global(.ctrl-btn.toggle::after) {
            width: 4px;
            height: 4px;
            margin-left: -2px;
            bottom: 4px;
        }

        .playback-pane.mode-np .play-btn {
            width: clamp(66px, 18.5vw, 76px);
            height: clamp(66px, 18.5vw, 76px);
            box-shadow: var(--shadow-md);
        }
    }
</style>
