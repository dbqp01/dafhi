<script lang="ts">
    import { onMount, untrack } from 'svelte';
    import { listen, type UnlistenFn } from '@tauri-apps/api/event';
    import { getCurrentWindow } from '@tauri-apps/api/window';
    import { Disc3, Maximize2, SkipBack, SkipForward, X } from 'lucide-svelte';
    import {
        auxPlayerControlCmd,
        closeFloatingPlayerCmd,
        extractAccentPaletteCmd,
        focusMainWindowCmd,
        formatDuration,
        formatTrackArtist,
        getLyricsCmd,
        getSettingsCmd,
        isTauriRuntime,
        resolveArtworkUrl,
    } from '../api';
    import { activeLineIndex, lineFill, lyricWindow, wordFills } from '../floating/compact-lyrics';
    import { FLOATING_BOUNDS_KEY } from '../floating/floating-bounds';
    import { AuxPlayback } from '../floating/aux-playback.svelte';
    import { calibrateAccentTokens } from '../color';
    import type { AppSettings, LyricsResult } from '../types';
    import CoverArt from './CoverArt.svelte';
    import PlayGlyph from './PlayGlyph.svelte';

    const playback = new AuxPlayback();
    const CJK = /[぀-ヿ㐀-鿿가-힯]/;

    let track = $derived(playback.track);
    let isPlaying = $derived(playback.isPlaying && !playback.isPaused);
    let artworkUrl = $derived(resolveArtworkUrl(track?.artworkId));

    // --- Synced lyrics -------------------------------------------------------
    let settings = $state.raw<AppSettings | null>(null);
    let lyrics = $state.raw<LyricsResult | null>(null);
    let lyricsKey = '';
    let lyricsRequest = 0;

    // Same anchor-and-nudge clock as the full lyrics view: samples arrive at
    // 30 Hz, rAF interpolates between them so the sweep never steps.
    let smoothPositionMs = $state(0);
    let clockAnchorMs = 0;
    let clockAnchorAt = 0;

    let activeIndex = $derived(
        lyrics ? activeLineIndex(lyrics.lines, smoothPositionMs) : -1,
    );
    let lyricRange = $derived(
        lyrics ? lyricWindow(lyrics.lines.length, activeIndex) : { start: 0, end: 0 },
    );

    // --- Seek ----------------------------------------------------------------
    let seekPreviewMs = $state<number | null>(null);
    let seekTimer: ReturnType<typeof setTimeout> | null = null;
    let displayPositionMs = $derived(seekPreviewMs ?? smoothPositionMs);
    let progressPct = $derived(
        playback.durationMs > 0
            ? Math.min(100, Math.max(0, (displayPositionMs / playback.durationMs) * 100))
            : 0,
    );

    // --- Theme ---------------------------------------------------------------
    let osPrefersDark = $state(true);
    let systemQuery: MediaQueryList | null = null;
    let coverAccent = $state<string | null>(null);
    const accentCache = new Map<string, string | null>();
    let accentRequest = 0;

    $effect(() => {
        const sample = playback.positionMs;
        const previewing = seekPreviewMs !== null;
        if (!isPlaying || previewing) {
            if (!previewing) {
                clockAnchorMs = sample;
                clockAnchorAt = performance.now();
                smoothPositionMs = sample;
            }
            return;
        }
        const now = performance.now();
        const predicted = clockAnchorMs + (now - clockAnchorAt);
        const error = sample - predicted;
        if (Math.abs(error) > 400) {
            // Seek, track change or resume: snap instead of easing.
            clockAnchorMs = sample;
            smoothPositionMs = sample;
        } else {
            clockAnchorMs = predicted + error * 0.12;
        }
        clockAnchorAt = now;
        if (clockAnchorMs >= untrack(() => smoothPositionMs)) {
            smoothPositionMs = clockAnchorMs;
        }
    });

    $effect(() => {
        if (!isPlaying) return;
        const frameInterval = 1000 / 30;
        let lastUpdate = 0;
        let frame = requestAnimationFrame(function tick(now) {
            if (now - lastUpdate >= frameInterval) {
                lastUpdate = now;
                const predicted = clockAnchorMs + (now - clockAnchorAt);
                if (predicted >= untrack(() => smoothPositionMs)) {
                    smoothPositionMs = predicted;
                }
            }
            frame = requestAnimationFrame(tick);
        });
        return () => cancelAnimationFrame(frame);
    });

    $effect(() => {
        const current = playback.track;
        const allowOnline = settings?.downloadLyricsOnline ?? false;
        if (!current) {
            lyricsRequest += 1;
            lyrics = null;
            lyricsKey = '';
            return;
        }
        const key = `${current.id}:${allowOnline ? 1 : 0}`;
        if (key === lyricsKey) return;
        lyricsKey = key;
        const request = ++lyricsRequest;
        lyrics = null;
        void getLyricsCmd(current, allowOnline, false)
            .then((result) => {
                if (request !== lyricsRequest) return;
                lyrics = result.isSynced && result.lines.length > 0 ? result : null;
            })
            .catch(() => {
                if (request === lyricsRequest) lyrics = null;
            });
    });

    $effect(() => {
        const request = ++accentRequest;
        const current = settings;
        const artworkId = playback.track?.artworkId ?? null;
        if (!current?.followAlbumCoverColor || !artworkId) {
            coverAccent = null;
            return;
        }
        if (accentCache.has(artworkId)) {
            coverAccent = accentCache.get(artworkId) ?? null;
            return;
        }
        coverAccent = null;
        void extractAccentPaletteCmd(artworkId)
            .then((palette) => {
                if (accentCache.size > 128) accentCache.clear();
                accentCache.set(artworkId, palette?.accent ?? null);
            })
            .catch(() => accentCache.set(artworkId, null))
            .finally(() => {
                if (request === accentRequest) coverAccent = accentCache.get(artworkId) ?? null;
            });
    });

    $effect(() => {
        const current = settings;
        if (!current) return;
        const mode: 'dark' | 'light' =
            current.theme === 'system' ? (osPrefersDark ? 'dark' : 'light') : current.theme;
        const accent = current.followAlbumCoverColor
            ? (coverAccent ?? current.fallbackAccentColor)
            : current.accentColor;
        const tokens = calibrateAccentTokens(accent, mode, {
            isDynamicCover: current.followAlbumCoverColor,
        });
        const root = document.documentElement;
        root.dataset.theme = mode;
        root.style.setProperty('--accent-color', tokens.accent);
        root.style.setProperty('--accent-color-hover', tokens.accentHover);
        root.style.setProperty('--accent-soft', tokens.accentSoft);
        root.style.setProperty('--accent-color-muted', tokens.accentMuted);
        root.style.setProperty('--accent-ring', tokens.accentRing);
        root.style.setProperty('--color-on-accent', tokens.onAccent);
        root.style.setProperty('--accent-text', tokens.accentText);
        root.style.setProperty('--accent-gradient-end', tokens.gradientEnd);
    });

    async function loadSettings(): Promise<void> {
        try {
            settings = await getSettingsCmd();
        } catch {
            // Keep the CSS defaults.
        }
    }

    function syncSystemTheme(): void {
        if (systemQuery) osPrefersDark = systemQuery.matches;
    }

    function snapClock(ms: number): void {
        smoothPositionMs = ms;
        clockAnchorMs = ms;
        clockAnchorAt = performance.now();
    }

    function onSeekInput(event: Event): void {
        const value = Number((event.currentTarget as HTMLInputElement).value);
        seekPreviewMs = value;
        snapClock(value);
    }

    function onSeekChange(event: Event): void {
        const value = Math.round(Number((event.currentTarget as HTMLInputElement).value));
        seekPreviewMs = value;
        snapClock(value);
        void auxPlayerControlCmd('seek', value);
        if (seekTimer) clearTimeout(seekTimer);
        // Hold the preview while the engine applies the seek, so the thumb
        // does not bounce back to the old position for a few frames.
        seekTimer = setTimeout(() => {
            seekTimer = null;
            if (seekPreviewMs === value) seekPreviewMs = null;
        }, 600);
    }

    // --- Bounds persistence --------------------------------------------------
    let boundsTimer: ReturnType<typeof setTimeout> | null = null;

    // shortcut: logical coordinates assume a uniform DPI; mixed-DPI setups may drift a little.
    async function persistBounds(): Promise<void> {
        try {
            const win = getCurrentWindow();
            const scale = await win.scaleFactor();
            if (!scale) return;
            const [position, size] = await Promise.all([win.outerPosition(), win.innerSize()]);
            localStorage.setItem(
                FLOATING_BOUNDS_KEY,
                JSON.stringify({
                    x: Math.round(position.x / scale),
                    y: Math.round(position.y / scale),
                    width: Math.round(size.width / scale),
                    height: Math.round(size.height / scale),
                }),
            );
        } catch {
            // The window may be closing; losing a position save is harmless.
        }
    }

    function scheduleBoundsSave(): void {
        if (boundsTimer) clearTimeout(boundsTimer);
        boundsTimer = setTimeout(() => {
            boundsTimer = null;
            void persistBounds();
        }, 250);
    }

    onMount(() => {
        void playback.start();
        void loadSettings();

        systemQuery = window.matchMedia('(prefers-color-scheme: dark)');
        osPrefersDark = systemQuery.matches;
        systemQuery.addEventListener('change', syncSystemTheme);

        let disposed = false;
        const unlisteners: UnlistenFn[] = [];
        const keep = (unlisten: UnlistenFn) => {
            if (disposed) unlisten();
            else unlisteners.push(unlisten);
        };

        if (isTauriRuntime()) {
            void listen('settings-changed', () => {
                void loadSettings();
            })
                .then(keep)
                .catch(() => {});
            try {
                const win = getCurrentWindow();
                void win.onMoved(scheduleBoundsSave).then(keep).catch(() => {});
                void win.onResized(scheduleBoundsSave).then(keep).catch(() => {});
            } catch {
                // Not running inside a Tauri window.
            }
        }

        return () => {
            disposed = true;
            for (const unlisten of unlisteners) unlisten();
            systemQuery?.removeEventListener('change', syncSystemTheme);
            if (seekTimer) clearTimeout(seekTimer);
            if (boundsTimer) clearTimeout(boundsTimer);
            playback.stop();
        };
    });
</script>

<div class="float-shell">
    {#if artworkUrl}
        <div
            class="float-backdrop"
            style:background-image={`url('${artworkUrl}')`}
            aria-hidden="true"
        ></div>
    {/if}

    <header class="float-bar">
        <button
            class="float-brand"
            title="Abrir Ciacco"
            aria-label="Abrir Ciacco"
            onclick={() => void focusMainWindowCmd()}
        >
            <img src="/favicon.svg" alt="" aria-hidden="true" />
            <span>Ciacco</span>
        </button>
        <div class="float-drag" data-tauri-drag-region></div>
        <button
            class="float-tool"
            aria-label="Abrir Ciacco"
            title="Abrir Ciacco"
            onclick={() => void focusMainWindowCmd()}
        >
            <Maximize2 size={13} />
        </button>
        <button
            class="float-tool close"
            aria-label="Cerrar reproductor flotante"
            title="Cerrar reproductor flotante"
            onclick={() => void closeFloatingPlayerCmd()}
        >
            <X size={14} />
        </button>
    </header>

    <div class="float-body" class:has-lyrics={lyrics !== null}>
        {#if track}
            <button
                class="float-cover"
                aria-label="Abrir reproducción actual"
                onclick={() => void focusMainWindowCmd()}
            >
                <CoverArt
                    artworkId={track.artworkId}
                    alt={track.albumTitle || track.title}
                    rounded="lg"
                    shadow="lg"
                />
            </button>

            <div class="float-meta">
                <p class="float-title truncate">{track.title || track.fileName}</p>
                <p class="float-artist truncate">{formatTrackArtist(track)}</p>
            </div>

            {#if lyrics}
                <div class="float-lyrics">
                    {#each lyrics.lines.slice(lyricRange.start, lyricRange.end) as line, offset}
                        {@const index = lyricRange.start + offset}
                        {@const isActive = index === activeIndex}
                        {@const words = isActive
                            ? wordFills(line, lyrics.lines[index + 1]?.timeMs, smoothPositionMs)
                            : null}
                        <p
                            class="lyric-line"
                            class:active={isActive}
                            class:cjk={CJK.test(line.text)}
                            style={`--fill: ${
                                isActive ? lineFill(lyrics.lines, index, smoothPositionMs) * 100 : 0
                            }%`}
                        >
                            {#if words}
                                {#each words as fill, wordIndex}
                                    <span
                                        class="lyric-word"
                                        style={`--fill: ${fill * 100}%`}
                                    >{line.words[wordIndex].text}</span>
                                {/each}
                            {:else}
                                {line.text}
                            {/if}
                        </p>
                    {/each}
                </div>
            {/if}

            <input
                class="float-seek"
                type="range"
                min="0"
                max={Math.max(1000, playback.durationMs)}
                step="250"
                value={displayPositionMs}
                aria-label="Posición de reproducción"
                style={`--seek-fill: ${progressPct}%`}
                oninput={onSeekInput}
                onchange={onSeekChange}
            />
            <div class="float-times tabular-num">
                <span>{formatDuration(displayPositionMs)}</span>
                <span>{formatDuration(playback.durationMs)}</span>
            </div>

            <div class="float-controls">
                <button
                    class="float-side"
                    aria-label="Canción anterior"
                    onclick={() => void auxPlayerControlCmd('previous')}
                >
                    <SkipBack size={19} fill="currentColor" />
                </button>
                <button
                    class="float-play accent-transition"
                    aria-label={isPlaying ? 'Pausar' : 'Reproducir'}
                    onclick={() => void auxPlayerControlCmd('toggle')}
                >
                    <PlayGlyph playing={isPlaying} size={21} />
                </button>
                <button
                    class="float-side"
                    aria-label="Siguiente canción"
                    onclick={() => void auxPlayerControlCmd('next')}
                >
                    <SkipForward size={19} fill="currentColor" />
                </button>
            </div>
        {:else}
            <div class="float-empty">
                <Disc3 size={46} strokeWidth={1.2} />
                <p>Nada en reproducción</p>
                <button class="float-open" onclick={() => void focusMainWindowCmd()}>
                    Abrir Ciacco
                </button>
            </div>
        {/if}
    </div>
</div>

<style>
    :global(html[data-window='floating-player']),
    :global(html[data-window='floating-player'] body),
    :global(html[data-window='floating-player'] #app) {
        background: transparent !important;
        overflow: hidden;
    }

    .float-shell {
        position: relative;
        width: 100%;
        height: 100%;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        border-radius: 18px;
        background: var(--bg-primary);
        box-shadow: inset 0 0 0 1px var(--border-subtle);
        isolation: isolate;
    }

    .float-shell::after {
        content: '';
        position: absolute;
        inset: 0;
        z-index: 0;
        pointer-events: none;
        background: linear-gradient(
            180deg,
            color-mix(in srgb, var(--bg-primary) 22%, transparent),
            color-mix(in srgb, var(--bg-primary) 66%, transparent) 58%,
            var(--bg-primary)
        );
    }

    .float-backdrop {
        position: absolute;
        inset: -16%;
        z-index: 0;
        background-size: cover;
        background-position: center;
        filter: blur(52px) saturate(1.4) brightness(0.44);
        transform: scale(1.12);
        pointer-events: none;
    }

    :global(html[data-theme='light']) .float-backdrop {
        filter: blur(52px) saturate(1.25) brightness(1.08);
        opacity: 0.5;
    }

    :global(html[data-theme='light']) .float-shell::after {
        background: linear-gradient(
            180deg,
            color-mix(in srgb, var(--bg-primary) 58%, transparent),
            color-mix(in srgb, var(--bg-primary) 82%, transparent) 55%,
            var(--bg-primary)
        );
    }

    .float-bar {
        position: relative;
        z-index: 2;
        height: 38px;
        display: flex;
        align-items: center;
        gap: 2px;
        padding: 0 6px 0 13px;
        flex-shrink: 0;
    }

    .float-brand {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        font-size: 12px;
        font-weight: 600;
        letter-spacing: 0.01em;
        color: var(--text-secondary);
        transition: color var(--dur-fast) ease;
    }

    .float-brand img {
        width: 14px;
        height: 14px;
    }

    .float-brand:hover {
        color: var(--text-primary);
    }

    .float-drag {
        flex: 1;
        align-self: stretch;
    }

    .float-tool {
        width: 28px;
        height: 28px;
        display: grid;
        place-items: center;
        border-radius: 8px;
        color: var(--text-muted);
        transition:
            color var(--dur-fast) ease,
            background-color var(--dur-fast) ease;
    }

    .float-tool:hover {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .float-tool.close:hover {
        color: var(--color-on-danger);
        background: var(--color-danger);
    }

    .float-body {
        position: relative;
        z-index: 2;
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 8px;
        padding: 0 20px 16px;
    }

    .float-cover {
        width: min(132px, 30vh);
        aspect-ratio: 1;
        border-radius: var(--cover-radius-lg);
        overflow: hidden;
        transition: transform 220ms var(--ease-out-quart);
    }

    .float-body:not(.has-lyrics) .float-cover {
        width: min(176px, 38vh);
    }

    .float-cover:hover {
        transform: scale(1.012);
    }

    .float-cover:active {
        transform: scale(0.985);
    }

    .float-meta {
        width: 100%;
        text-align: center;
        min-width: 0;
    }

    .float-title {
        font-size: 16px;
        font-weight: 600;
        letter-spacing: -0.012em;
    }

    .float-artist {
        margin-top: 1px;
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .float-lyrics {
        width: 100%;
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
        justify-content: center;
        gap: 4px;
        overflow: hidden;
        mask-image: linear-gradient(180deg, transparent, #000 16%, #000 84%, transparent);
    }

    .lyric-line {
        margin: 0;
        font-size: 13px;
        line-height: 1.35;
        text-align: center;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        color: var(--text-muted);
        opacity: 0.62;
        transition:
            opacity 220ms ease,
            font-size 220ms ease;
    }

    .lyric-line.active {
        font-size: 14.5px;
        font-weight: 600;
        opacity: 1;
        color: transparent;
        background-image: linear-gradient(
            90deg,
            var(--accent-color) var(--fill, 0%),
            var(--text-primary) var(--fill, 0%)
        );
        -webkit-background-clip: text;
        background-clip: text;
    }

    .lyric-line.active .lyric-word {
        display: inline;
        margin-right: 0.26em;
        color: transparent;
        background-image: linear-gradient(
            90deg,
            var(--accent-color) var(--fill, 0%),
            var(--text-primary) var(--fill, 0%)
        );
        -webkit-background-clip: text;
        background-clip: text;
    }

    .lyric-line.active .lyric-word:last-child,
    .lyric-line.active.cjk .lyric-word {
        margin-right: 0;
    }

    .float-seek {
        -webkit-appearance: none;
        appearance: none;
        width: 100%;
        height: 16px;
        margin: 0;
        padding: 0;
        background: transparent;
        cursor: pointer;
    }

    .float-seek:focus-visible {
        outline: none;
    }

    .float-seek::-webkit-slider-runnable-track {
        height: 3px;
        border-radius: 999px;
        background: linear-gradient(
            90deg,
            var(--accent-color) var(--seek-fill, 0%),
            var(--border-subtle) var(--seek-fill, 0%)
        );
    }

    .float-seek::-webkit-slider-thumb {
        -webkit-appearance: none;
        width: 11px;
        height: 11px;
        margin-top: -4px;
        border-radius: 50%;
        background: var(--accent-color);
        box-shadow: 0 1px 4px rgb(0 0 0 / 0.35);
        opacity: 0;
        transition: opacity 120ms ease;
    }

    .float-seek:hover::-webkit-slider-thumb,
    .float-seek:focus-visible::-webkit-slider-thumb,
    .float-seek:active::-webkit-slider-thumb {
        opacity: 1;
    }

    .float-times {
        width: 100%;
        display: flex;
        justify-content: space-between;
        font-size: 10.5px;
        color: var(--text-muted);
    }

    .float-controls {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 16px;
    }

    .float-side {
        width: 36px;
        height: 36px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
        transition:
            color var(--dur-fast) ease,
            background-color var(--dur-fast) ease,
            transform var(--dur-fast) var(--ease-spring);
    }

    .float-side:hover {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    .float-side:active {
        transform: scale(0.88);
    }

    .float-play {
        width: 46px;
        height: 46px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        box-shadow: var(--shadow-md);
        transition:
            background-color var(--dur-fast) ease,
            transform var(--dur-fast) var(--ease-spring);
    }

    .float-play:hover {
        background: var(--accent-color-hover);
        transform: scale(1.05);
    }

    .float-play:active {
        transform: scale(0.92);
    }

    .float-empty {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 10px;
        color: var(--text-muted);
        text-align: center;
    }

    .float-empty p {
        font-size: 13px;
    }

    .float-open {
        margin-top: 4px;
        padding: 7px 14px;
        border-radius: 999px;
        font-size: 12.5px;
        font-weight: 600;
        color: var(--color-on-accent);
        background: var(--accent-color);
        transition: background-color var(--dur-fast) ease;
    }

    .float-open:hover {
        background: var(--accent-color-hover);
    }
</style>
