<script lang="ts">
    import {
        ArrowLeft,
        ChevronDown,
        Copy,
        Disc3,
        Heart,
        ListOrdered,
        ListPlus,
        Minimize2,
        Minus,
        MonitorSmartphone,
        MoreHorizontal,
        Radio,
        SlidersHorizontal,
        Smartphone,
        Square,
        Timer,
        X,
    } from 'lucide-svelte';
    import { onMount, untrack } from 'svelte';
    import { onDestroy } from 'svelte';
    import { quartOut } from 'svelte/easing';
    import { MediaQuery } from 'svelte/reactivity';
    import { fade } from 'svelte/transition';
    import {
        closeWindow,
        formatDuration,
        formatTrackArtist,
        minimizeWindow,
        resolveArtworkUrl,
        toggleMaximizeWindow,
    } from '../api';
    import ArtistInfoPanel from '../components/ArtistInfoPanel.svelte';
    import BloomCanvas from '../components/BloomCanvas.svelte';
    import CoverArt from '../components/CoverArt.svelte';
    import BlurredArt from '../components/BlurredArt.svelte';
    import DeviceSessionsSheet from '../components/DeviceSessionsSheet.svelte';
    import LyricsMenu from '../components/LyricsMenu.svelte';
    import PlaybackBar from '../components/PlaybackBar.svelte';
    import PlayGlyph from '../components/PlayGlyph.svelte';
    import PlayingBars from '../components/PlayingBars.svelte';
    import QueueDrawer from '../components/QueueDrawer.svelte';
    import SleepTimerPanel from '../components/SleepTimerPanel.svelte';
    import SyncedLyrics from '../components/SyncedLyrics.svelte';
    import TrackAnalysisBadge from '../components/TrackAnalysisBadge.svelte';
    import { isAndroidUA } from '../mobile';
    import { appStore } from '../stores/app.svelte';
    import { deviceSessions } from '../stores/devices.svelte';
    import type { NowPlayingTab, Track } from '../types';

    type Section = 'cover' | 'lyrics' | 'artist';
    type PaneTab = 'lyrics' | 'artist' | 'queue';

    // Narrow: one scrolling column (cover, transport, up next, lyrics, artist). Wide: player left, tabbed pane right.
    const paneTabs: { id: PaneTab; label: string }[] = [
        { id: 'lyrics', label: 'Letra' },
        { id: 'queue', label: 'A continuación' },
        { id: 'artist', label: 'Artista' },
    ];
    // shortcut: Up next renders at most 50 rows unvirtualized, the full list lives in QueueDrawer.
    const UP_NEXT_LIMIT = 50;

    interface Props {
        onBack: () => void;
    }

    let { onBack }: Props = $props();

    const wide = new MediaQuery('(min-width: 769px)');
    const reduceMotion = new MediaQuery('(prefers-reduced-motion: reduce)');

    let mobileMode = $state<'music' | 'lyrics'>(appStore.nowPlayingTab === 'lyrics' ? 'lyrics' : 'music');
    let deviceSheetOpen = $state(false);
    let moreSheetOpen = $state(false);
    let moreSubView = $state<'main' | 'timer'>('main');
    let morePlaylistsOpen = $state(false);
    let tapX = $state('50%');
    let tapY = $state('50%');
    let isHidden = $state(
        typeof document !== 'undefined' ? document.visibilityState === 'hidden' : false,
    );
    // Player column that carries --np-energy. Not the shell: a per-frame write
    // there would invalidate the lyric pane's whole span tree every frame.
    let heroEl = $state<HTMLDivElement | null>(null);
    let heroCoverEl = $state<HTMLButtonElement | null>(null);
    let moreBtnEl = $state<HTMLButtonElement | null>(null);
    let moreSheetEl = $state<HTMLDivElement | null>(null);
    let moreSheetWasOpen = false;

    // Android hardware back closes the options sheet or lyrics mode before returning.
    const viewBack = (): boolean => {
        if (deviceSheetOpen) {
            deviceSheetOpen = false;
            return true;
        }
        if (moreSheetOpen) {
            if (moreSubView === 'timer') {
                moreSubView = 'main';
            } else {
                moreSheetOpen = false;
            }
            return true;
        }
        if (!wide.current && mobileMode === 'lyrics') {
            mobileMode = 'music';
            return true;
        }
        return false;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => appStore.clearViewBack(viewBack));

    function openMoreSheet() {
        moreSubView = 'main';
        morePlaylistsOpen = false;
        moreSheetOpen = true;
    }

    // The playback-bar cover rises and grows into the hero cover: a transform-only
    // WAAPI flight on the real element (composited, no snapshot, no extra node).
    function flyCoverIn(origin: DOMRect | null) {
        const el = heroCoverEl;
        if (!origin || !el || reduceMotion.current) return;
        const target = el.getBoundingClientRect();
        if (target.width < 1 || origin.width < 1) return;
        const scale = origin.width / target.width;
        const dx = origin.left + origin.width / 2 - (target.left + target.width / 2);
        const dy = origin.top + origin.height / 2 - (target.top + target.height / 2);
        // A same-size cover still reads as the flight when it has somewhere to travel.
        if (Math.abs(scale - 1) < 0.03 && Math.hypot(dx, dy) < 10) return;
        el.animate(
            [
                {
                    transform: `translate3d(${dx.toFixed(1)}px, ${dy.toFixed(1)}px, 0) scale(${scale.toFixed(4)})`,
                },
                { transform: 'translate3d(0, 0, 0) scale(1)' },
            ],
            { duration: 480, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
        );
        // The reflection sits at the landing spot from the first frame; hold it back
        // until the cover is nearly home, then let it surface with the landing.
        const reflection = el.parentElement?.querySelector<HTMLElement>('.cover-reflection');
        if (reflection) {
            const settled = getComputedStyle(reflection).opacity;
            reflection.animate([{ opacity: 0 }, { opacity: settled }], {
                duration: 220,
                delay: 260,
                easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
                fill: 'backwards',
            });
        }
    }

    function onHeroCoverClick(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        tapX = `${(((e.clientX - rect.left) / Math.max(1, rect.width)) * 100).toFixed(1)}%`;
        tapY = `${(((e.clientY - rect.top) / Math.max(1, rect.height)) * 100).toFixed(1)}%`;
        void appStore.togglePlayPause();
    }

    async function copyTrackInfo() {
        if (!track) return;
        const info = `${track.title || track.fileName} — ${formatTrackArtist(track)}${
            track.albumTitle ? ` (${track.albumTitle})` : ''
        }`;
        moreSheetOpen = false;
        try {
            await navigator.clipboard.writeText(info);
            appStore.showToast('Título y artista copiados');
        } catch {
            appStore.showToast('Portapapeles no disponible');
        }
    }

    $effect(() => {
        const open = moreSheetOpen && Boolean(track);
        void moreSubView;
        if (open) {
            moreSheetEl?.focus();
        } else if (moreSheetWasOpen) {
            moreBtnEl?.focus();
        }
        moreSheetWasOpen = open;
    });

    function handleMoreSheetKeydown(e: KeyboardEvent) {
        if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            moreSheetOpen = false;
            return;
        }
        if (e.key !== 'Tab' || !moreSheetEl) return;
        const focusables = Array.from(
            moreSheetEl.querySelectorAll<HTMLElement>(
                'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
            ),
        );
        if (focusables.length === 0) {
            e.preventDefault();
            return;
        }
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        const active = document.activeElement;
        if (e.shiftKey && (active === first || active === moreSheetEl)) {
            e.preventDefault();
            last.focus();
        } else if (!e.shiftKey && (active === last || active === moreSheetEl)) {
            e.preventDefault();
            first.focus();
        }
    }

    // Idle immersion: only the window controls retreat; tabs and transport always stay.
    const IDLE_MS = 5000;
    let chromeIdle = $state(false);
    let idleTimer: ReturnType<typeof setTimeout> | null = null;
    let topbarEl = $state<HTMLElement | null>(null);

    function scheduleIdle() {
        if (idleTimer) clearTimeout(idleTimer);
        idleTimer = setTimeout(() => {
            // Never retreat under a resting pointer or focused control: the first
            // click would then only wake the bar instead of pressing the button.
            // Unfocused windows get no pointermove, so the bar must stay live there.
            if (
                !document.hasFocus() ||
                appStore.queueDrawerOpen ||
                appStore.eqModalOpen ||
                topbarEl?.matches(':hover') ||
                topbarEl?.contains(document.activeElement)
            ) {
                scheduleIdle();
                return;
            }
            chromeIdle = true;
        }, IDLE_MS);
    }

    function wakeChrome() {
        if (chromeIdle) chromeIdle = false;
        scheduleIdle();
    }

    onMount(() => {
        wakeChrome();
        // One-shot: the rect the playback bar left for this mount. Consumed here so
        // every later visit (sidebar, keyboard, back) keeps the plain enter animation.
        const flipOrigin = appStore.coverFlipOrigin;
        appStore.coverFlipOrigin = null;
        flyCoverIn(flipOrigin);
        const onVis = () => {
            isHidden = document.visibilityState === 'hidden';
        };
        document.addEventListener('visibilitychange', onVis);
        window.addEventListener('pointermove', wakeChrome, { passive: true });
        window.addEventListener('pointerdown', wakeChrome, { passive: true });
        window.addEventListener('keydown', wakeChrome);
        return () => {
            if (idleTimer) clearTimeout(idleTimer);
            document.removeEventListener('visibilitychange', onVis);
            window.removeEventListener('pointermove', wakeChrome);
            window.removeEventListener('pointerdown', wakeChrome);
            window.removeEventListener('keydown', wakeChrome);
        };
    });

    // "FLAC · 44.1 kHz · 900 kbps" — the technical detail an audiophile player owes.
    function audioQualityLabel(t: Track | null): string {
        if (!t) return '';
        const dot = t.fileName.lastIndexOf('.');
        const kind = dot >= 0 ? t.fileName.slice(dot + 1).toUpperCase() : '';
        const khz =
            t.sampleRate > 0
                ? `${(t.sampleRate / 1000).toFixed(t.sampleRate % 1000 === 0 ? 0 : 1)} kHz`
                : '';
        const kbps = t.bitRate > 0 ? `${Math.round(t.bitRate)} kbps` : '';
        return [kind, khz, kbps].filter(Boolean).join(' · ');
    }

    let track = $derived(appStore.playback.currentTrack);
    let isPlaying = $derived(appStore.playback.isPlaying && !appStore.playback.isPaused);

    let metaEl = $state<HTMLElement | null>(null);
    let metaAnim: Animation | null = null;
    // Initialized to the mounted track so only later changes rise.
    let lastMetaId: number | null = untrack(() => track?.id ?? null);

    // The cover crossfades on track change; its text rises with it. WAAPI touches
    // only this wrapper, never the PlayingBars siblings.
    $effect(() => {
        const id = track?.id ?? null;
        if (id === lastMetaId) return;
        lastMetaId = id;
        if (!metaEl || id === null || reduceMotion.current) return;
        metaAnim?.cancel();
        metaAnim = metaEl.animate(
            [
                { opacity: 0, transform: 'translate3d(0, 6px, 0)' },
                { opacity: 1, transform: 'none' },
            ],
            { duration: 210, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
        );
    });

    // Captured once: a View Transition mount must not start the sheet entrance, or its
    // opacity 0 and translate are baked into the new-state screenshot.
    const enterAnimates = !appStore.viewTransitionActive;

    // Music energy: backend RMS & low-band transients eased into --np-energy / --np-kick
    // for PlayingBars & cover glow. Plain locals + direct DOM writes avoid Svelte re-renders.
    let energy = 0;
    let lowEnergy = 0;
    let lowBaseline = 0;
    let kickImpulse = 0;

    $effect(() => {
        const hero = heroEl; // dependency: re-arm when the styled hero mounts (Lyrics mode has none)
        const playing = isPlaying; // dependency: re-arm on play/pause transitions
        const hidden = isHidden;
        const lite = Boolean(appStore.settings.liteMode);
        if (hidden || lite || !hero) {
            if (hero) {
                hero.style.setProperty('--np-energy', '0');
                hero.style.setProperty('--np-kick', '0');
            }
            return;
        }
        let lastWritten = '';
        let lastTs = performance.now();
        let raf = 0;
        // 45 fps on desktop for snappy cover thump; 24 fps on Android to keep mobile WebView fluid.
        const frameInterval = isAndroidUA ? 1000 / 24 : 1000 / 45;

        const easeBand = (cur: number, target: number, dt: number, attack: number, release: number) => {
            const tau = target > cur ? attack : release;
            let next = cur + (target - cur) * (1 - Math.exp(-dt / tau));
            if (Math.abs(target - next) < 0.002) next = target;
            return next;
        };

        const frame = (now: number) => {
            if (now - lastTs < frameInterval) {
                raf = requestAnimationFrame(frame);
                return;
            }
            const dt = Math.min(64, now - lastTs); // clamp after stalls/tab switches
            lastTs = now;
            const target = playing ? Math.min(1, appStore.playback.level * 2.6) : 0;
            const rawLow = playing
                ? Math.min(1, (appStore.playback.levelLow ?? appStore.playback.level) * 2.4)
                : 0;

            if (reduceMotion.current) {
                energy = playing ? 0.55 : 0;
                lowEnergy = 0;
                lowBaseline = 0;
                kickImpulse = 0;
            } else {
                energy = easeBand(energy, target, dt, 90, 320);
                lowEnergy = easeBand(lowEnergy, rawLow, dt, 35, 190);
                lowBaseline = easeBand(lowBaseline, rawLow, dt, 240, 400);
                const backendKick = playing ? Math.min(1, Math.max(0, appStore.playback.kickImpulse ?? 0)) : 0;
                const transient = Math.max(backendKick, Math.max(0, (rawLow - lowBaseline) * 2.8));
                kickImpulse = easeBand(kickImpulse, Math.min(1, transient), dt, 12, 125);
            }

            const kick = Math.min(1, kickImpulse * 0.92 + lowEnergy * 0.28);
            const sig = `${Math.round(energy * 500)}:${Math.round(kick * 500)}`;
            if (sig !== lastWritten) {
                lastWritten = sig;
                hero.style.setProperty('--np-energy', energy.toFixed(3));
                hero.style.setProperty('--np-kick', kick.toFixed(3));
            }
            if (playing || energy > 0 || kick > 0) {
                raf = requestAnimationFrame(frame);
            } else {
                raf = 0;
            }
        };

        raf = requestAnimationFrame(frame);
        return () => cancelAnimationFrame(raf);
    });
    let primaryArtist = $derived(track ? track.artists[0] ?? track.albumArtists[0] ?? '' : '');
    let artistNames = $derived(
        track ? (track.artists.length > 0 ? track.artists : track.albumArtists) : [],
    );
    let backdropUrl = $derived(resolveArtworkUrl(track?.artworkId));

    let currentTab = $derived<Section>(appStore.nowPlayingTab);
    let upNext = $state(false);
    let paneTab = $derived<PaneTab>(upNext ? 'queue' : currentTab === 'artist' ? 'artist' : 'lyrics');

    $effect(() => {
        void appStore.nowPlayingTab;
        upNext = false;
    });

    $effect(() => {
        if (wide.current) return;
        if (appStore.nowPlayingTab === 'lyrics') mobileMode = 'lyrics';
        else if (appStore.nowPlayingTab === 'cover') mobileMode = 'music';
    });

    function selectSection(id: NowPlayingTab) {
        appStore.nowPlayingTab = id;
        upNext = false;
        if (!wide.current) {
            mobileMode = id === 'lyrics' ? 'lyrics' : 'music';
        }
    }

    function selectPane(id: PaneTab) {
        if (id === 'queue') upNext = true;
        else selectSection(id);
    }

    // Swipe left/right steps through the tabs of the current layout.
    let touchX = 0;
    let touchY = 0;

    let swipeIgnored = false;

    function onNpTouchStart(event: TouchEvent) {
        const touch = event.touches[0];
        if (!touch) return;
        // Dragging the seek bar or volume must never also flip tabs.
        swipeIgnored = !!(event.target as Element | null)?.closest('[role="slider"], input');
        touchX = touch.clientX;
        touchY = touch.clientY;
    }

    function onNpTouchEnd(event: TouchEvent) {
        const touch = event.changedTouches[0];
        if (!touch) return;
        const dx = touch.clientX - touchX;
        const dy = touch.clientY - touchY;
        // Narrow layout is one vertical scroll: a sideways swipe jumping sections felt like a mis-tap.
        if (swipeIgnored || !wide.current) return;
        if (Math.abs(dx) < 64 || Math.abs(dx) < Math.abs(dy) * 1.4) return;
        const step = dx < 0 ? 1 : -1;
        const idx = paneTabs.findIndex((t) => t.id === paneTab);
        const next = paneTabs[Math.max(0, Math.min(paneTabs.length - 1, idx + step))];
        if (next.id !== paneTab) selectPane(next.id);
    }

    let localArtistStats = $derived.by(() => {
        if (!primaryArtist) return { albumCount: 0, trackCount: 0 };
        const target = primaryArtist.toLowerCase();
        const found = appStore.artists.find((a) => a.name.toLowerCase() === target);
        if (found) return { albumCount: found.albumCount, trackCount: found.trackCount };
        const tracks = appStore.tracks.filter(
            (t) =>
                t.artists.some((ar) => ar.toLowerCase() === target) ||
                t.albumArtists.some((ar) => ar.toLowerCase() === target),
        );
        const albums = new Set(tracks.map((t) => t.albumKey));
        return { albumCount: albums.size, trackCount: tracks.length };
    });

    // Source plus how the timing was obtained, so "local file" never hides
    // whether the lyric is word-, line- or not synced at all.
    let lyricsSourceLabel = $derived.by(() => {
        const lyr = appStore.lyrics;
        if (!lyr || lyr.source === 'none' || (!lyr.text.trim() && lyr.lines.length === 0)) {
            return 'Sin letra';
        }
        const source =
            lyr.createdLyrics === true
                ? 'Letra generada'
                : lyr.source === 'embedded'
                  ? 'Letra incrustada'
                  : lyr.source === 'lrclib'
                    ? 'LRCLIB'
                    : 'Letra local';
        if (!lyr.isSynced || lyr.lines.length === 0) return `${source} · sin sincronizar`;
        if (lyr.hasWordTiming) return `${source} · por palabra`;
        const heuristic =
            appStore.settings.karaokeHeuristic &&
            lyr.lines.some(
                (line) => line.words.length > 0 && line.words.every((word) => word.synthetic),
            );
        return `${source} · por línea${heuristic ? ' · heurística' : ''}`;
    });

    let lyricsSourceTitle = $derived.by(() => {
        const quality = appStore.lyrics?.alignmentQuality;
        if (quality === null || quality === undefined) return lyricsSourceLabel;
        return `${lyricsSourceLabel} · confianza ${Math.round(quality * 100)}%`;
    });

    let upNextStart = $derived((appStore.playback.queueIndex ?? -1) + 1);
    let upNextTracks = $derived(
        appStore.playback.queue.slice(upNextStart, upNextStart + UP_NEXT_LIMIT),
    );
    let progressRatio = $derived(
        appStore.playback.durationMs > 0
            ? Math.max(0, Math.min(1, appStore.playback.positionMs / appStore.playback.durationMs))
            : 0,
    );
    function handleTablistKeydown(
        e: KeyboardEvent,
        ids: readonly string[],
        currentIndex: number,
        selectId: (id: string) => void,
    ) {
        let nextIndex = -1;
        if (e.key === 'ArrowRight') nextIndex = (currentIndex + 1) % ids.length;
        else if (e.key === 'ArrowLeft') nextIndex = (currentIndex - 1 + ids.length) % ids.length;
        else if (e.key === 'Home') nextIndex = 0;
        else if (e.key === 'End') nextIndex = ids.length - 1;
        if (nextIndex < 0) return;
        e.preventDefault();
        selectId(ids[nextIndex]);
        const list = (e.currentTarget as HTMLElement).closest('[role="tablist"]');
        const tabs = list?.querySelectorAll<HTMLElement>('[role="tab"]');
        tabs?.[nextIndex]?.focus();
    }
</script>

{#snippet tabBar(
    tabs: { id: string; label: string }[],
    active: string,
    onSelect: (id: string) => void,
    label: string,
)}
    <div
        class="tabbar"
        role="tablist"
        aria-label={label}
        style="--n:{tabs.length}; --i:{Math.max(0, tabs.findIndex((t) => t.id === active))}"
    >
        {#each tabs as tab, idx (tab.id)}
            <button
                id="np-tab-{tab.id}"
                class="tab"
                class:active={active === tab.id}
                role="tab"
                aria-selected={active === tab.id}
                aria-controls="np-panel-{tab.id}"
                tabindex={active === tab.id ? 0 : -1}
                onclick={() => onSelect(tab.id)}
                onkeydown={(e) =>
                    handleTablistKeydown(
                        e,
                        tabs.map((t) => t.id),
                        idx,
                        onSelect,
                    )}
            >
                {tab.label}
            </button>
        {/each}
        <span class="tab-indicator" aria-hidden="true"></span>
    </div>
{/snippet}

{#snippet upRow(t: Track, index: number)}
    <div
        class="up-row"
        role="button"
        tabindex="0"
        onclick={() => void appStore.playFromQueue(index)}
        onkeydown={(e) => {
            if (e.target !== e.currentTarget) return;
            if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                void appStore.playFromQueue(index);
            }
        }}
        oncontextmenu={(e) => appStore.openTrackContextMenu(e, t, appStore.playback.queue)}
    >
        <CoverArt artworkId={t.artworkId} size={40} rounded="sm" />
        <span class="up-meta">
            <span class="up-title truncate">{t.title || t.fileName}</span>
            <span class="up-artist truncate">{formatTrackArtist(t)}</span>
        </span>
        <span class="up-dur tabular-num">{formatDuration(t.durationMs)}</span>
        <button
            class="up-remove"
            aria-label="Quitar de la cola"
            title="Quitar de la cola"
            onclick={(e) => {
                e.stopPropagation();
                appStore.removeFromQueue(index);
            }}
        >
            <X size={14} />
        </button>
    </div>
{/snippet}

{#snippet lyricsBlock()}
    {#if track}
        <SyncedLyrics
            lyrics={appStore.lyrics}
            loading={appStore.lyricsLoading}
            positionMs={appStore.playback.positionMs}
            isPlaying={isPlaying}
            levelLow={appStore.playback.levelLow}
            sourceLabel={lyricsSourceLabel}
            sourceTitle={lyricsSourceTitle}
            onSeek={(ms) => void appStore.seek(ms)}
            onRefresh={() => void appStore.fetchLyricsForTrack(track, true)}
        />
    {/if}
{/snippet}

{#snippet artistBlock()}
    <ArtistInfoPanel
        artistName={primaryArtist}
        artistInfo={appStore.artistInfo}
        loading={appStore.artistInfoLoading}
        localAlbumCount={localArtistStats.albumCount}
        localTrackCount={localArtistStats.trackCount}
        onRefresh={() => {
            if (primaryArtist) void appStore.fetchArtistInfo(primaryArtist, true);
        }}
    />
{/snippet}

<div
    class="now-playing-shell"
    class:dp-np-enter={enterAnimates}
    class:chrome-idle={chromeIdle}
    class:queue-open={appStore.queueDrawerOpen}
    class:wide={wide.current}
>
    <!-- Backdrop modes: blurred cover, ambient gradient, minimal solid + live 3-band reactive bloom -->
    <div class="backdrop-layer" aria-hidden="true">
        {#if appStore.nowPlayingBackdrop === 'blurred'}
            <div class="backdrop-base"></div>
            {#if backdropUrl}
                <BlurredArt src={backdropUrl} class="backdrop-tile {appStore.effectiveTheme === 'light' ? 'light' : ''}" />
            {/if}
            <div class="backdrop-scrim"></div>
        {:else if appStore.nowPlayingBackdrop === 'gradient'}
            <div class="backdrop-ambient"></div>
        {:else}
            <div class="backdrop-solid"></div>
        {/if}

        {#if appStore.nowPlayingBackdrop !== 'solid'}
            <BloomCanvas
                artworkSrc={backdropUrl}
                intensity="full"
                bloomIntensity={appStore.settings.bloomIntensity ?? 'intense'}
                bloomStyle={appStore.settings.bloomStyle ?? 'bokeh'}
                class="np-bloom-canvas"
            />
        {/if}
    </div>

    <header class="np-topbar" class:android-ua={isAndroidUA} bind:this={topbarEl}>
        <button
            class="square-btn back-btn"
            title="Volver (Esc)"
            aria-label="Volver"
            onclick={onBack}
        >
            {#if !wide.current}
                <ChevronDown size={22} />
            {:else}
                <ArrowLeft size={18} />
            {/if}
        </button>

        {#if !wide.current && track}
            <div class="mode-pill-wrap">
                <div class="mode-pill" data-mode={mobileMode} role="tablist" aria-label="Modo de vista">
                    <span class="mode-pill-thumb" aria-hidden="true"></span>
                    <button
                        id="np-mobile-tab-music"
                        class="mode-pill-btn"
                        class:active={mobileMode === 'music'}
                        role="tab"
                        aria-selected={mobileMode === 'music'}
                        aria-controls="np-mobile-panel-music"
                        tabindex={mobileMode === 'music' ? 0 : -1}
                        onclick={() => (mobileMode = 'music')}
                        onkeydown={(e) =>
                            handleTablistKeydown(e, ['music', 'lyrics'], 0, (id) => {
                                mobileMode = id as 'music' | 'lyrics';
                            })}
                    >
                        Música
                    </button>
                    <button
                        id="np-mobile-tab-lyrics"
                        class="mode-pill-btn"
                        class:active={mobileMode === 'lyrics'}
                        role="tab"
                        aria-selected={mobileMode === 'lyrics'}
                        aria-controls="np-mobile-panel-lyrics"
                        tabindex={mobileMode === 'lyrics' ? 0 : -1}
                        onclick={() => (mobileMode = 'lyrics')}
                        onkeydown={(e) =>
                            handleTablistKeydown(e, ['music', 'lyrics'], 1, (id) => {
                                mobileMode = id as 'music' | 'lyrics';
                            })}
                    >
                        Letra
                    </button>
                </div>
            </div>
        {/if}

        <div class="drag-region" data-tauri-drag-region></div>

        {#if !wide.current && track}
            <button
                class="square-btn more-btn"
                aria-label="Más opciones"
                bind:this={moreBtnEl}
                onclick={openMoreSheet}
            >
                <MoreHorizontal size={21} />
            </button>
        {/if}

        {#if !isAndroidUA}
            <div class="win-controls">
                <button
                    class="square-btn"
                    title="Minirreproductor"
                    aria-label="Cambiar al minirreproductor"
                    onclick={() => appStore.enterMiniPlayer()}
                >
                    <Minimize2 size={15} />
                </button>
                <button
                    class="square-btn"
                    title="Minimizar"
                    aria-label="Minimizar ventana"
                    onclick={() => void minimizeWindow()}
                >
                    <Minus size={14} />
                </button>
                <button
                    class="square-btn"
                    title="Maximizar o restaurar"
                    aria-label="Maximizar ventana"
                    onclick={() => void toggleMaximizeWindow()}
                >
                    <Square size={11} />
                </button>
                <button
                    class="square-btn close"
                    title="Cerrar"
                    aria-label="Cerrar ventana"
                    onclick={() => void closeWindow()}
                >
                    <X size={14} />
                </button>
            </div>
        {/if}
    </header>

    {#if deviceSessions.resonance}
        <div class="np-res-bar" role="status">
            <Radio size={14} />
            <span class="np-res-label">En resonancia</span>
            <span class="np-res-members truncate">
                Este equipo + {deviceSessions.resonance.devices.join(' + ')}
            </span>
            <button class="np-res-close" onclick={() => deviceSessions.stopResonance()}>
                Cerrar
            </button>
        </div>
    {/if}

    <div class="np-workspace">
        <main
            class="np-stage"
            ontouchstart={onNpTouchStart}
            ontouchend={onNpTouchEnd}
        >
            {#if !track}
                <div class="nothing-playing">
                    <Disc3 size={64} strokeWidth={1.2} />
                    <h2>No se está reproduciendo nada</h2>
                    <p>Elige una canción de tu colección para verla aquí.</p>
                    <button class="return-btn accent-transition" onclick={onBack}>
                        Ir a la colección
                    </button>
                </div>
            {:else if !wide.current && mobileMode === 'lyrics'}
                <div
                    id="np-mobile-panel-lyrics"
                    class="mobile-lyrics-stage dp-view-enter"
                    role="tabpanel"
                    aria-labelledby="np-mobile-tab-lyrics"
                >
                    <div class="ml-header">
                        <CoverArt
                            artworkId={track.artworkId}
                            alt={track.albumTitle || track.title}
                            size={38}
                            rounded="sm"
                        />
                        <div class="ml-meta">
                            <div class="ml-title truncate">{track.title || track.fileName}</div>
                            <div class="ml-sub truncate">{formatTrackArtist(track)}</div>
                        </div>
                        <LyricsMenu {track} compact />
                    </div>
                    <div class="ml-body">{@render lyricsBlock()}</div>
                    <div class="ml-footer">
                        <button
                            class="ml-queue-btn"
                            aria-label="A continuación"
                            title="A continuación"
                            onclick={() => {
                                appStore.queueDrawerOpen = true;
                            }}
                        >
                            <ListOrdered size={20} />
                            {#if upNextTracks.length > 0}
                                <span class="ml-queue-count tabular-num">{upNextTracks.length}</span>
                            {/if}
                        </button>
                        <div class="ml-progress" aria-hidden="true">
                            <div class="ml-progress-fill" style="transform: scaleX({progressRatio});"></div>
                        </div>
                        <button
                            class="ml-device-btn"
                            class:is-live={Boolean(deviceSessions.resonance)}
                            aria-label="Dispositivos"
                            title="Dispositivos"
                            onclick={() => (deviceSheetOpen = true)}
                        >
                            <Smartphone size={19} />
                        </button>
                        <button
                            class="ml-play-btn accent-transition"
                            aria-label={isPlaying ? 'Pausar' : 'Reproducir'}
                            onclick={() => void appStore.togglePlayPause()}
                        >
                            <PlayGlyph playing={isPlaying} size={22} />
                        </button>
                    </div>
                </div>
            {:else}
                <div
                    id="np-mobile-panel-music"
                    class="np-hero"
                    role={!wide.current ? 'tabpanel' : undefined}
                    aria-labelledby={!wide.current ? 'np-mobile-tab-music' : undefined}
                    bind:this={heroEl}
                >
                    <div class="hero-inner">
                        <div class="cover-stage" class:paused={!isPlaying}>
                            <button
                                class="hero-cover"
                                bind:this={heroCoverEl}
                                style="--tap-x: {tapX}; --tap-y: {tapY};"
                                title={isPlaying ? 'Pausar' : 'Reproducir'}
                                aria-label={isPlaying ? 'Pausar' : 'Reproducir'}
                                onclick={onHeroCoverClick}
                            >
                                {#key track.id}
                                    <div
                                        class="cover-fade-wrap"
                                        out:fade={appStore.viewTransitionActive ||
                                        reduceMotion.current
                                            ? { duration: 0 }
                                            : { duration: 200, easing: quartOut }}
                                    >
                                        <div
                                            class="cover-fade-layer"
                                            class:dp-cover-crossfade={!appStore.viewTransitionActive}
                                        >
                                            <CoverArt
                                                artworkId={track.artworkId}
                                                alt={track.albumTitle || track.title}
                                                rounded="md"
                                                shadow="lg"
                                            />
                                        </div>
                                    </div>
                                {/key}
                                <span class="cover-wipe" aria-hidden="true">
                                    <span class="cover-wipe-circle"></span>
                                    <span class="cover-wipe-pill">
                                        <PlayGlyph playing={false} size={28} />
                                    </span>
                                </span>
                            </button>
                            <div class="cover-reflection" aria-hidden="true">
                                {#if backdropUrl}
                                    <img src={backdropUrl} alt="" draggable="false" decoding="async" />
                                {/if}
                            </div>
                        </div>

                        <div class="hero-meta-row">
                            <div class="hero-meta" bind:this={metaEl}>
                                <h1 class="sc-title" title={track.title || track.fileName}
                                    >{track.title || track.fileName}</h1
                                >
                                <div class="sc-artist-row">
                                    <PlayingBars paused={!isPlaying} size="md" energy />
                                    <span class="sc-artist">
                                        {#if artistNames.length > 0}
                                            {#each artistNames as name, i (name)}
                                                <button
                                                    class="np-link"
                                                    title={`Ir a ${name}`}
                                                    onclick={() => appStore.goToArtist(name)}
                                                    >{name}</button
                                                >{i < artistNames.length - 1 ? ', ' : ''}
                                            {/each}
                                        {:else}
                                            {formatTrackArtist(track)}
                                        {/if}
                                    </span>
                                </div>
                                <div class="sc-album">
                                    <button
                                        class="np-link"
                                        title="Ir al álbum"
                                        onclick={() => appStore.goToAlbum(track.albumKey)}
                                        >{track.albumTitle || 'Álbum desconocido'}</button
                                    >
                                    {#if track.year > 0}
                                        <span class="tabular-num">{track.year}</span>
                                    {/if}
                                    {#if audioQualityLabel(track)}
                                        <span class="sc-quality tabular-num">{audioQualityLabel(track)}</span>
                                    {/if}
                                </div>
                                <TrackAnalysisBadge {track} />
                            </div>

                            <button
                                class="love-btn inline-love"
                                class:loved={appStore.trackLove(track) === 1}
                                aria-label="Me gusta"
                                title="Me gusta"
                                aria-pressed={appStore.trackLove(track) === 1}
                                onclick={() => void appStore.toggleTrackLove(track)}
                            >
                                <Heart
                                    size={wide.current ? 22 : 24}
                                    fill={appStore.trackLove(track) === 1 ? 'currentColor' : 'none'}
                                />
                            </button>
                        </div>

                        <div class="np-transport">
                            <PlaybackBar mode="now-playing" />
                        </div>

                        {#if !wide.current}
                            <div class="np-utility-row">
                                <button
                                    class="np-utility-btn"
                                    onclick={() => {
                                        appStore.queueDrawerOpen = true;
                                    }}
                                >
                                    <ListOrdered size={17} />
                                    <span>A continuación</span>
                                    {#if upNextTracks.length > 0}
                                        <span class="np-utility-count tabular-num"
                                            >{upNextTracks.length}</span
                                        >
                                    {/if}
                                </button>
                            </div>
                        {/if}
                    </div>
                </div>

                {#if wide.current}
                    <aside class="np-pane">
                        <div class="pane-head">
                            {@render tabBar(paneTabs, paneTab, (id) => selectPane(id as PaneTab), 'Paneles de reproducción')}
                            {#if paneTab === 'lyrics'}
                                <div class="lyrics-pane-actions">
                                    <button
                                        class="np-device-btn"
                                        class:is-live={Boolean(deviceSessions.resonance)}
                                        aria-label="Dispositivos"
                                        title="Dispositivos"
                                        onclick={() => (deviceSheetOpen = true)}
                                    >
                                        <MonitorSmartphone size={15} />
                                    </button>
                                    {#if track}<LyricsMenu {track} />{/if}
                                </div>
                            {/if}
                        </div>
                        <div class="pane-body">
                            {#key paneTab}
                                <div
                                    id="np-panel-{paneTab}"
                                    class="pane-view"
                                    role="tabpanel"
                                    aria-labelledby="np-tab-{paneTab}"
                                >
                                    {#if paneTab === 'lyrics'}
                                        {@render lyricsBlock()}
                                    {:else if paneTab === 'artist'}
                                        {@render artistBlock()}
                                    {:else if upNextTracks.length === 0}
                                        <p class="up-next-empty">No hay nada más a continuación.</p>
                                    {:else}
                                        <div class="up-next">
                                            {#each upNextTracks as t, j (`${t.id}-${upNextStart + j}`)}
                                                {@render upRow(t, upNextStart + j)}
                                            {/each}
                                        </div>
                                    {/if}
                                </div>
                            {/key}
                        </div>
                    </aside>
                {:else}
                    <section class="np-section artist-scroll-card">
                        <div class="section-head">
                            <h2>Acerca del artista</h2>
                        </div>
                        {@render artistBlock()}
                    </section>
                {/if}
            {/if}
        </main>

        <QueueDrawer />
    </div>

    <DeviceSessionsSheet open={deviceSheetOpen} onclose={() => (deviceSheetOpen = false)} />

    {#if moreSheetOpen && track}
        <div
            class="more-backdrop"
            role="presentation"
            onclick={() => {
                moreSheetOpen = false;
            }}
        >
            <div
                class="more-sheet"
                role="dialog"
                aria-modal="true"
                aria-label="Opciones de reproducción"
                tabindex="-1"
                bind:this={moreSheetEl}
                onclick={(e) => e.stopPropagation()}
                onkeydown={handleMoreSheetKeydown}
            >
                {#if moreSubView === 'main'}
                    <div class="more-head">
                        <span>Opciones</span>
                        <button
                            class="more-close"
                            aria-label="Cerrar opciones"
                            onclick={() => {
                                moreSheetOpen = false;
                            }}
                        >
                            <X size={18} />
                        </button>
                    </div>

                    <button
                        class="more-row"
                        onclick={() => {
                            moreSheetOpen = false;
                            appStore.eqModalOpen = true;
                        }}
                    >
                        <span class="more-row-left"><SlidersHorizontal size={17} /><span>Ecualizador</span></span>
                        <span class="more-row-val">{appStore.equalizer.enabled ? appStore.equalizer.preset : 'Apagado'}</span>
                    </button>

                    <button
                        class="more-row"
                        onclick={() => {
                            moreSubView = 'timer';
                        }}
                    >
                        <span class="more-row-left"><Timer size={17} /><span>Temporizador</span></span>
                        <span class="more-row-val tabular-num">{appStore.sleepTimerBadge ?? 'Apagado'}</span>
                    </button>

                    <button
                        class="more-row"
                        onclick={() => {
                            morePlaylistsOpen = !morePlaylistsOpen;
                        }}
                    >
                        <span class="more-row-left"><ListPlus size={17} /><span>Guardar en playlist</span></span>
                        <span class="more-row-val tabular-num">{appStore.customPlaylists.length}</span>
                    </button>

                    {#if morePlaylistsOpen}
                        <div class="more-sublist">
                            {#if appStore.customPlaylists.length === 0}
                                <div class="more-empty">Todavía no hay playlists</div>
                            {:else}
                                {#each appStore.customPlaylists as pl (pl.id)}
                                    <button
                                        class="more-subrow truncate"
                                        onclick={() => {
                                            void appStore.addTrackToCustomPlaylist(pl.id, track.id);
                                            moreSheetOpen = false;
                                            appStore.showToast(`Guardada en "${pl.name}"`);
                                        }}
                                    >
                                        + {pl.name}
                                    </button>
                                {/each}
                            {/if}
                        </div>
                    {/if}

                    <button class="more-row" onclick={() => void copyTrackInfo()}>
                        <span class="more-row-left"><Copy size={17} /><span>Copiar título y artista</span></span>
                    </button>
                {:else}
                    <div class="more-head">
                        <button
                            class="more-back"
                            onclick={() => {
                                moreSubView = 'main';
                            }}
                        >
                            <ArrowLeft size={16} />
                            <span>Volver</span>
                        </button>
                        <span>Temporizador</span>
                        <span class="more-spacer"></span>
                    </div>

                    <SleepTimerPanel
                        variant="sheet"
                        onClose={() => {
                            moreSheetOpen = false;
                        }}
                    />
                {/if}
            </div>
        </div>
    {/if}

</div>

<style>
    .now-playing-shell {
        position: relative;
        width: 100%;
        height: 100%;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        background: var(--bg-primary);
        --np-energy: 0;
        --np-kick: 0;
    }

    /* Backdrop */
    .backdrop-layer {
        position: absolute;
        inset: 0;
        z-index: 0;
        overflow: hidden;
        pointer-events: none;
    }

    .backdrop-base {
        position: absolute;
        inset: 0;
        background: var(--ambient);
    }

    .backdrop-layer :global(.backdrop-tile) {
        --art-opacity: 0.24;
    }

    .backdrop-layer :global(.backdrop-tile.light) {
        --art-opacity: 0.22;
    }

    .backdrop-scrim {
        position: absolute;
        inset: 0;
        background:
            radial-gradient(
                ellipse 75% 65% at 50% 44%,
                var(--scrim-radial-center) 0%,
                var(--scrim-radial-edge) 100%
            ),
            linear-gradient(
                180deg,
                var(--scrim-top) 0%,
                var(--scrim-mid) 46%,
                var(--scrim-bot) 100%
            );
    }

    .backdrop-ambient {
        position: absolute;
        inset: 0;
        background:
            radial-gradient(ellipse 70% 60% at 18% 22%, var(--ambient-2) 0%, transparent 72%),
            radial-gradient(ellipse 60% 55% at 85% 80%, var(--accent-soft) 0%, transparent 70%),
            linear-gradient(180deg, var(--ambient) 0%, var(--bg-primary) 100%);
    }

    .backdrop-solid {
        position: absolute;
        inset: 0;
        background: var(--bg-primary);
    }

    /* GPU-upscaled 144fps reactive bloom canvas */
    .backdrop-layer :global(.np-bloom-canvas) {
        z-index: 2;
    }

    /* Top bar */
    .np-topbar {
        position: relative;
        z-index: 20;
        height: var(--titlebar-height);
        display: flex;
        align-items: stretch;
        flex-shrink: 0;
        transition: opacity 900ms var(--ease-out-soft);
    }

    /* Desktop immersion: pointer activity wakes the bar; touch keeps it visible. */
    @media (hover: hover) and (pointer: fine) {
        .chrome-idle .np-topbar {
            opacity: 0;
            pointer-events: none;
        }

        .chrome-idle {
            cursor: none;
        }
    }

    .win-controls {
        display: flex;
        align-items: stretch;
        transition:
            opacity 900ms var(--ease-out-soft),
            visibility 0s 900ms;
    }

    .chrome-idle .win-controls {
        opacity: 0;
        visibility: hidden;
        pointer-events: none;
    }

    .drag-region {
        flex: 1;
    }

    .square-btn {
        width: 46px;
        height: var(--titlebar-height);
        display: grid;
        place-items: center;
        color: var(--text-primary);
        opacity: 0.82;
        transition:
            opacity var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .square-btn:hover {
        opacity: 1;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .square-btn:active {
        transform: scale(0.92);
    }

    .square-btn.close:hover {
        background: var(--color-danger);
        color: var(--color-on-danger);
    }

    /* Tabs: text labels over a sliding accent underline */
    .tabbar {
        position: relative;
        display: grid;
        grid-template-columns: repeat(var(--n), minmax(0, 1fr));
        min-width: 0;
    }

    .tab {
        min-height: 44px;
        padding: 0 14px;
        font-size: 15px;
        font-weight: 500;
        color: var(--text-secondary);
        white-space: nowrap;
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .tab:hover {
        color: var(--text-primary);
    }

    .tab:active {
        transform: scale(0.94);
    }

    .tab.active {
        color: var(--text-primary);
    }

    .tab-indicator {
        position: absolute;
        left: 0;
        bottom: 0;
        width: calc(100% / var(--n));
        height: 3px;
        display: flex;
        justify-content: center;
        pointer-events: none;
        transform: translate3d(calc(var(--i) * 100%), 0, 0);
        transition: transform 340ms cubic-bezier(0.34, 1.25, 0.64, 1);
        will-change: transform;
    }

    .tab-indicator::before {
        content: '';
        width: min(56px, 70%);
        height: 100%;
        border-radius: 3px;
        background: var(--accent-color);
    }

    .np-res-bar {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-shrink: 0;
        min-height: 34px;
        padding: 0 16px;
        border-bottom: 1px solid var(--border-subtle);
        background: color-mix(in srgb, var(--accent-color) 9%, transparent);
        color: var(--text-secondary);
        font-size: 11.5px;
    }

    .np-res-label {
        flex-shrink: 0;
        font-family: var(--font-mono);
        font-size: 9.5px;
        font-weight: 600;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .np-res-members {
        flex: 1;
        min-width: 0;
        color: var(--text-primary);
    }

    .np-res-close {
        flex-shrink: 0;
        height: 24px;
        padding: 0 8px;
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
        font-size: 10.5px;
        font-weight: 600;
    }

    .np-res-close:hover {
        color: var(--text-primary);
        border-color: var(--border-strong);
        background: var(--bg-hover);
    }

    /* Workspace */
    .np-workspace {
        position: relative;
        z-index: 10;
        flex: 1;
        min-height: 0;
        display: flex;
        overflow: hidden;
    }

    .np-stage {
        position: relative;
        flex: 1;
        min-width: 0;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        touch-action: pan-y;
        scrollbar-width: none;
    }

    .np-stage::-webkit-scrollbar {
        display: none;
    }

    .wide .np-stage {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1.1fr);
        gap: clamp(32px, 4vw, 72px);
        padding: 4px clamp(28px, 4vw, 72px) 28px;
        overflow: hidden;
    }

    .nothing-playing {
        grid-column: 1 / -1;
        height: 100%;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 12px;
        text-align: center;
        color: var(--text-secondary);
        padding: 32px;
    }

    .nothing-playing h2 {
        font-size: 24px;
        font-weight: 400;
        letter-spacing: -0.015em;
        color: var(--text-primary);
    }

    .return-btn {
        margin-top: 6px;
        min-height: 44px;
        padding: 0 20px;
        border-radius: 999px;
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 13.5px;
        font-weight: 500;
    }

    .return-btn:hover {
        background: var(--accent-color-hover);
    }

    /* Hero: cover, meta, actions, transport */
    .np-hero {
        display: flex;
        justify-content: center;
        padding: 8px 20px 20px;
        scroll-margin-top: 0;
    }

    .wide .np-hero {
        align-items: safe center;
        padding: 8px 0;
        min-height: 0;
        overflow-y: auto;
        scrollbar-width: none;
    }

    .hero-inner {
        --cover-size: min(84vw, 50vh, 400px);
        width: 100%;
        max-width: 440px;
        display: flex;
        flex-direction: column;
        gap: 14px;
    }

    .wide .hero-inner {
        --cover-size: clamp(200px, min(28vw, 38vh), 400px);
        width: max(var(--cover-size), 320px);
        max-width: none;
        margin: auto 0;
    }

    .cover-stage {
        position: relative;
        width: var(--cover-size);
        height: var(--cover-size);
        align-self: center;
        /* Room for the reflection below the cover */
        margin-bottom: calc(var(--cover-size) * 0.1);
        transform: scale(1) translate3d(0, 0, 0);
        transition: transform 360ms cubic-bezier(0.22, 1, 0.36, 1);
        will-change: transform;
    }

    .cover-stage.paused {
        transform: scale(0.95) translate3d(0, 3px, 0);
    }

    /* Mirrored bottom edge of the cover: energy stretches and brightens it.
       Absolute + transform/opacity only, so loudness never triggers layout. */
    .cover-reflection {
        position: absolute;
        top: calc(100% + 2px);
        left: 0;
        right: 0;
        height: calc(var(--cover-size) * 0.1);
        overflow: hidden;
        pointer-events: none;
        background: linear-gradient(180deg, var(--accent-color-muted), transparent 78%);
        opacity: calc(0.14 + var(--np-energy) * 0.26);
        transform: scaleY(calc(0.55 + var(--np-energy) * 0.45));
        transform-origin: top center;
        mask-image: linear-gradient(180deg, #000 0%, transparent 100%);
        -webkit-mask-image: linear-gradient(180deg, #000 0%, transparent 100%);
        will-change: opacity, transform;
    }

    .cover-reflection img {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        height: var(--cover-size);
        object-fit: cover;
        border-radius: var(--cover-radius-md, var(--radius-md));
        transform: scaleY(-1);
    }

    .hero-cover {
        position: relative;
        width: 100%;
        height: 100%;
        display: block;
        cursor: pointer;
        overflow: hidden;
        border-radius: var(--cover-radius-lg);
        /* Weighted studio beat pulse driven directly by JS-eased --np-kick (no double CSS transition). */
        transform: scale(calc(1 + var(--np-kick, 0) * 0.028 + var(--np-energy, 0) * 0.01));
        will-change: transform;
        view-transition-name: np-art;
    }

    .cover-stage.paused .hero-cover {
        transform: scale(1);
        transition: transform 280ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    /* Crisp static specular top rim highlight over the artwork */
    .hero-cover::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: inherit;
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.14);
        pointer-events: none;
        z-index: 2;
    }

    :global(:root[data-theme='light']) .hero-cover::after {
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.32);
    }

    @media (hover: hover) {
        .hero-cover:hover {
            transform: scale(1.018) translate3d(0, -2px, 0);
        }

        .cover-stage.paused .hero-cover:hover {
            transform: scale(0.975) translate3d(0, 0, 0);
        }
    }

    .hero-cover:active {
        transform: scale(0.97);
    }

    .cover-fade-wrap {
        position: absolute;
        inset: 0;
    }

    .cover-fade-layer {
        width: 100%;
        height: 100%;
    }

    .hero-meta {
        display: flex;
        flex-direction: column;
        gap: 6px;
        min-width: 0;
    }

    .sc-title {
        font-size: 20px;
        font-weight: 600;
        letter-spacing: -0.012em;
        line-height: 1.3;
        color: var(--text-primary);
        overflow-wrap: break-word;
        min-width: 0;
        /* Long track lists in the title must not push artist and album details off screen. */
        display: -webkit-box;
        -webkit-box-orient: vertical;
        line-clamp: 2;
        -webkit-line-clamp: 2;
        overflow: hidden;
    }

    .wide .sc-title {
        font-size: 30px;
        line-clamp: 3;
        -webkit-line-clamp: 3;
    }

    .sc-artist-row {
        min-width: 0;
        line-height: 1.35;
    }

    /* Inline so wrapped artist names start at the left edge, not after the bars. */
    .sc-artist-row :global(.playing-bars) {
        margin-right: 8px;
        vertical-align: -1px;
    }

    .sc-artist {
        display: inline;
        font-size: 15px;
        color: var(--text-primary);
        opacity: 0.82;
        overflow-wrap: break-word;
    }

    .sc-album {
        display: flex;
        flex-wrap: wrap;
        column-gap: 14px;
        font-size: 13px;
        color: var(--text-secondary);
    }

    .sc-quality {
        color: var(--text-muted);
    }

    /* Artist and album names navigate like the mini player's do. */
    .np-link {
        font: inherit;
        color: inherit;
        padding: 0;
        max-width: 100%;
        text-align: inherit;
    }

    .np-link:hover {
        color: var(--accent-text);
        text-decoration: underline;
        text-underline-offset: 3px;
    }

    .love-btn {
        width: 44px;
        height: 44px;
        display: grid;
        place-items: center;
        border-radius: 50%;
        color: var(--text-secondary);
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            transform 260ms var(--ease-spring);
    }

    .love-btn:hover {
        color: var(--text-primary);
    }

    .love-btn:active {
        transform: scale(0.92);
    }

    .love-btn.loved {
        color: var(--color-love);
    }

    /* PlaybackBar rendered inline as the transport block */
    .np-transport :global(footer.playback-pane) {
        height: auto;
        background: transparent;
        padding: 0;
        gap: 8px;
        z-index: auto;
    }

    .np-transport :global(footer.playback-pane .play-btn) {
        width: 64px;
        height: 64px;
        box-shadow: var(--shadow-md);
    }

    .np-transport :global(footer.playback-pane .play-btn svg) {
        width: 26px;
        height: 26px;
    }

    @media (min-width: 769px) {
        .now-playing-shell .np-transport :global(.controls-row) {
            display: flex;
            flex-direction: column;
            align-items: center;
            gap: 14px;
            padding: 0;
        }

        .now-playing-shell .np-transport :global(.zone-left) {
            display: none;
        }

        .now-playing-shell .np-transport :global(.zone-center) {
            width: 100%;
            max-width: 360px;
            justify-content: space-between;
        }

        .now-playing-shell .np-transport :global(.zone-center .ctrl-btn) {
            width: 44px;
            height: 44px;
        }

        .now-playing-shell .np-transport :global(.zone-right) {
            justify-content: center;
        }
    }

    /* Wide: right pane with persistent tabs */
    .np-pane {
        min-height: 0;
        display: flex;
        flex-direction: column;
        padding-left: clamp(20px, 2.5vw, 40px);
        border-left: 1px solid var(--border-subtle);
    }

    .pane-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 16px;
        border-bottom: 1px solid var(--border-subtle);
        flex-shrink: 0;
    }

    .pane-head .tabbar {
        width: min(100%, 360px);
    }

    .lyrics-pane-actions {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }

    .np-device-btn {
        display: grid;
        place-items: center;
        width: 30px;
        height: 30px;
        flex-shrink: 0;
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
    }

    .np-device-btn:hover {
        color: var(--text-primary);
        border-color: var(--border-strong);
        background: var(--bg-hover);
    }

    .np-device-btn.is-live {
        color: var(--accent-text);
        border-color: var(--accent-ring);
    }

    .pane-body {
        flex: 1;
        min-height: 0;
        position: relative;
    }

    .pane-view {
        height: 100%;
        padding-top: 16px;
        animation: dp-view-enter 260ms var(--ease-out-quart) both;
    }

    .up-next {
        height: 100%;
        overflow-y: auto;
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding-right: 4px;
    }

    .up-row {
        display: grid;
        grid-template-columns: 40px minmax(0, 1fr) auto auto;
        align-items: center;
        gap: 10px;
        padding: 6px 8px;
        border-radius: var(--radius-md);
        text-align: left;
        cursor: pointer;
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .up-row:hover {
        background: var(--bg-hover);
    }

    .up-remove {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-muted);
        opacity: 0;
        transition:
            opacity var(--dur-fast) ease,
            color var(--dur-fast) ease,
            background-color var(--dur-fast) ease,
            transform var(--dur-fast) var(--ease-spring);
    }

    .up-row:hover .up-remove,
    .up-remove:focus-visible {
        opacity: 1;
    }

    .up-remove:hover {
        color: var(--text-primary);
        background: var(--bg-active);
    }

    .up-remove:active {
        transform: scale(0.92);
    }

    .up-meta {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }

    .up-title {
        font-size: 13.5px;
        font-weight: 500;
        color: var(--text-primary);
    }

    .up-artist,
    .up-dur {
        font-size: 12px;
        color: var(--text-secondary);
    }

    .up-next-empty {
        padding-top: 24px;
        font-size: 13.5px;
        color: var(--text-secondary);
    }

    /* Narrow: sections below the player */
    .np-section {
        padding: 12px 20px 28px;
        max-width: 640px;
        margin: 0 auto;
        scroll-margin-top: 0;
    }

    .np-section:last-child {
        padding-bottom: calc(32px + var(--safe-bottom));
    }

    .section-head {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 12px;
        padding-bottom: 10px;
        margin-bottom: 8px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .section-head h2 {
        font-size: 20px;
        font-weight: 600;
        letter-spacing: -0.01em;
        color: var(--text-primary);
    }

    .mode-pill-wrap {
        flex: 1;
        display: flex;
        justify-content: center;
        align-items: center;
        min-width: 0;
    }

    .mode-pill {
        position: relative;
        display: inline-grid;
        grid-template-columns: 1fr 1fr;
        padding: 3px;
        border-radius: var(--radius-md);
        background: color-mix(in srgb, var(--text-primary) 9%, transparent);
        border: 1px solid var(--border-subtle);
    }

    .mode-pill-thumb {
        position: absolute;
        top: 3px;
        bottom: 3px;
        left: 3px;
        width: calc(50% - 3px);
        border-radius: 6px;
        background: var(--accent-color);
        transition: transform 240ms var(--ease-spring);
        z-index: 0;
    }

    .mode-pill[data-mode='lyrics'] .mode-pill-thumb {
        transform: translateX(100%);
    }

    .mode-pill-btn {
        position: relative;
        z-index: 1;
        min-height: 44px;
        padding: 0 18px;
        font-size: 13px;
        font-weight: 600;
        color: var(--text-secondary);
        transition: color var(--dur-fast) ease;
    }

    .mode-pill-btn.active {
        color: var(--color-on-accent);
    }

    .hero-meta-row {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 10px;
        min-width: 0;
    }

    .hero-meta-row .hero-meta {
        flex: 1;
    }

    .inline-love {
        flex-shrink: 0;
        width: 48px;
        height: 48px;
    }

    .cover-stage.paused .hero-cover {
        transform: scale(0.96) translate3d(0, 2px, 0);
    }

    .cover-stage.paused .cover-reflection {
        opacity: 0.08;
    }

    /* GPU compositor-only circular wipe (transform + opacity only: 144Hz smooth on Android) */
    .cover-wipe {
        position: absolute;
        inset: 0;
        display: grid;
        place-items: center;
        border-radius: inherit;
        overflow: hidden;
        pointer-events: none;
    }

    .cover-wipe-circle {
        position: absolute;
        left: var(--tap-x, 50%);
        top: var(--tap-y, 50%);
        width: 285%;
        aspect-ratio: 1;
        border-radius: 50%;
        background: rgba(0, 0, 0, 0.56);
        transform: translate(-50%, -50%) scale(0);
        opacity: 0;
        transition:
            transform 160ms var(--ease-out-quart),
            opacity 140ms ease;
        will-change: transform, opacity;
    }

    .cover-stage.paused .cover-wipe-circle {
        transform: translate(-50%, -50%) scale(1);
        opacity: 1;
    }

    .cover-wipe-pill {
        position: relative;
        z-index: 1;
        width: 62px;
        height: 62px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        box-shadow: var(--shadow-lg);
        transform: scale(0.7);
        opacity: 0;
        transition:
            transform 180ms var(--ease-spring),
            opacity 140ms ease;
        will-change: transform, opacity;
    }

    .cover-stage.paused .cover-wipe-pill {
        transform: scale(1);
        opacity: 1;
    }

    /* Full-stage mobile Lyrics mode */
    .mobile-lyrics-stage {
        height: 100%;
        display: flex;
        flex-direction: column;
        padding: 4px 20px calc(14px + var(--safe-bottom));
        min-height: 0;
    }

    .ml-header {
        display: flex;
        align-items: center;
        gap: 10px;
        padding-bottom: 12px;
        border-bottom: 1px solid var(--border-subtle);
        flex-shrink: 0;
    }

    .ml-meta {
        flex: 1;
        min-width: 0;
    }

    .ml-title {
        font-size: 14.5px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .ml-sub {
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .ml-body {
        flex: 1;
        min-height: 0;
        padding: 10px 0;
    }

    .ml-footer {
        display: flex;
        align-items: center;
        gap: 14px;
        padding-top: 8px;
        flex-shrink: 0;
    }

    .ml-queue-btn {
        position: relative;
        width: 44px;
        height: 44px;
        flex-shrink: 0;
        display: grid;
        place-items: center;
        border-radius: 10px;
        color: var(--text-secondary);
    }

    .ml-queue-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ml-device-btn {
        position: relative;
        width: 44px;
        height: 44px;
        flex-shrink: 0;
        display: grid;
        place-items: center;
        border-radius: 10px;
        color: var(--text-secondary);
    }

    .ml-device-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ml-device-btn.is-live {
        color: var(--accent-text);
    }

    .ml-device-btn.is-live::after {
        content: '';
        position: absolute;
        top: 6px;
        right: 6px;
        width: 5px;
        height: 5px;
        border-radius: 2px;
        background: var(--accent-color);
    }

    .ml-queue-count {
        position: absolute;
        top: 3px;
        right: 1px;
        min-width: 16px;
        height: 16px;
        padding: 0 4px;
        display: grid;
        place-items: center;
        border-radius: 5px;
        background: var(--bg-elevated);
        color: var(--text-secondary);
        font-size: 9.5px;
    }

    .ml-progress {
        flex: 1;
        height: 3px;
        border-radius: 999px;
        background: color-mix(in srgb, var(--text-primary) 16%, transparent);
        overflow: hidden;
    }

    .ml-progress-fill {
        width: 100%;
        height: 100%;
        background: var(--accent-color);
        transform-origin: left center;
        will-change: transform;
    }

    .ml-play-btn {
        width: 48px;
        height: 48px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
        transition: transform var(--dur-fast) var(--ease-spring);
    }

    .ml-play-btn:active {
        transform: scale(0.92);
    }

    /* Integrated "A continuación" row on mobile: part of the player, not a floating pill. */
    .np-utility-row {
        margin-top: -2px;
        padding-top: 10px;
        border-top: 1px solid var(--border-subtle);
        animation: dp-rise-in 540ms var(--ease-out-quart) 340ms backwards;
    }

    .np-utility-btn {
        width: 100%;
        height: 40px;
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 0 4px;
        border-radius: 8px;
        color: var(--text-secondary);
        font-size: 13px;
        font-weight: 500;
        text-align: left;
    }

    .np-utility-btn:hover {
        color: var(--text-primary);
    }

    .np-utility-count {
        margin-left: auto;
        min-width: 20px;
        height: 20px;
        padding: 0 6px;
        display: grid;
        place-items: center;
        border-radius: 5px;
        background: var(--bg-hover);
        color: var(--text-muted);
        font-size: 11px;
    }

    /* Pure-black monochrome options & sleep timer sheet */
    .more-backdrop {
        position: fixed;
        inset: 0;
        z-index: 140;
        background: rgba(0, 0, 0, 0.72);
        display: flex;
        align-items: flex-end;
    }

    .more-sheet {
        width: 100%;
        max-height: 82vh;
        overflow-y: auto;
        background: var(--bg-primary);
        border-top: 1px solid var(--border-strong);
        border-radius: 24px 24px 0 0;
        padding: 14px 16px calc(18px + var(--safe-bottom));
        display: flex;
        flex-direction: column;
        gap: 6px;
        animation: dp-sheet-up 200ms var(--ease-out-quart) both;
        outline: none;
    }

    .more-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 0 4px 10px;
        border-bottom: 1px solid var(--border-subtle);
        font-size: 15px;
        font-weight: 600;
    }

    .more-close,
    .more-back {
        min-width: 44px;
        height: 44px;
        border-radius: 999px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        color: var(--text-secondary);
        font-size: 13.5px;
    }

    .more-spacer {
        width: 44px;
    }

    .more-row {
        width: 100%;
        min-height: 48px;
        padding: 0 10px;
        border-radius: 12px;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        font-size: 14.5px;
        color: var(--text-primary);
    }

    .more-row:active {
        background: var(--bg-active);
    }

    .more-row-left {
        display: inline-flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
    }

    .more-row-val {
        font-size: 13px;
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .more-sublist {
        display: flex;
        flex-direction: column;
        padding: 4px 0 4px 28px;
        gap: 2px;
    }

    .more-subrow {
        min-height: 44px;
        padding: 0 10px;
        border-radius: 10px;
        text-align: left;
        font-size: 14px;
        color: var(--text-secondary);
    }

    .more-empty {
        padding: 8px 10px;
        font-size: 13px;
        color: var(--text-muted);
    }

    .artist-scroll-card {
        padding-bottom: calc(96px + var(--safe-bottom)) !important;
    }

    /* Atomic entrance: the stage assembles part by part, never as one block. */
    .np-topbar > * {
        animation: dp-rise-in 420ms var(--ease-out-quart) backwards;
    }

    .np-topbar > :nth-child(2) { animation-delay: 40ms; }
    .np-topbar > :nth-child(3) { animation-delay: 70ms; }
    .np-topbar > :nth-child(4) { animation-delay: 100ms; }
    .np-topbar > :nth-child(n + 5) { animation-delay: 120ms; }

    .cover-stage {
        animation: dp-rise-in 620ms var(--ease-out-quart) 60ms backwards;
    }

    .sc-title {
        animation: dp-rise-in 480ms var(--ease-out-quart) 150ms backwards;
    }

    .sc-artist-row {
        animation: dp-rise-in 480ms var(--ease-out-quart) 190ms backwards;
    }

    .sc-album {
        animation: dp-rise-in 480ms var(--ease-out-quart) 230ms backwards;
    }

    .inline-love {
        animation: dp-rise-in 480ms var(--ease-out-quart) 270ms backwards;
    }

    .np-transport {
        animation: dp-rise-in 520ms var(--ease-out-quart) 300ms backwards;
    }

    .np-pane .pane-head {
        animation: dp-rise-in 520ms var(--ease-out-quart) 340ms backwards;
    }

    @media (max-width: 768px) {
        .np-topbar {
            height: calc(56px + var(--safe-top));
            padding: var(--safe-top) 8px 0;
            display: grid;
            grid-template-columns: 44px minmax(0, 1fr) 44px;
            align-items: center;
            gap: 4px;
        }

        /* The drawer lives inside this z-10 stacking context; lift it so the
           open queue covers the z-20 topbar instead of leaving it clickable. */
        .now-playing-shell.queue-open .np-workspace {
            z-index: 30;
        }

        .square-btn.back-btn,
        .square-btn.more-btn {
            width: 44px;
            height: 44px;
            border-radius: 50%;
            opacity: 0.95;
            flex-shrink: 0;
        }

        .drag-region,
        .win-controls {
            display: none;
        }
    }
</style>
