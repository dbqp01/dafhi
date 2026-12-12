<script lang="ts">
    import { Tooltip } from 'bits-ui';
    import { onDestroy, onMount, type Component } from 'svelte';
    import { resolveArtworkUrl } from './lib/api';
    import BloomCanvas from './lib/components/BloomCanvas.svelte';
    import MobileBottomNav from './lib/components/MobileBottomNav.svelte';
    import EcosystemPill from './lib/components/EcosystemPill.svelte';
    import PlaybackBar from './lib/components/PlaybackBar.svelte';
    import QueueDrawer from './lib/components/QueueDrawer.svelte';
    import Titlebar from './lib/components/Titlebar.svelte';
    import TrackContextMenu from './lib/components/TrackContextMenu.svelte';
    import { isAndroidUA } from './lib/mobile';
    import { appStore } from './lib/stores/app.svelte';
    import type { NavSection } from './lib/types';
    import HomeView from './lib/views/HomeView.svelte';

    type LazyLoader = () => Promise<{ default: Component<any> }>;

    const LAZY_LOADERS: Record<string, LazyLoader> = {
        highlights: () => import('./lib/views/HighlightsView.svelte'),
        artists: () => import('./lib/views/ArtistsView.svelte'),
        genres: () => import('./lib/views/GenresView.svelte'),
        albums: () => import('./lib/views/AlbumsView.svelte'),
        tracks: () => import('./lib/views/TracksView.svelte'),
        folders: () => import('./lib/views/FoldersView.svelte'),
        playlists: () => import('./lib/views/PlaylistsView.svelte'),
        sync: () => import('./lib/views/SyncView.svelte'),
        settings: () => import('./lib/views/SettingsView.svelte'),
        'now-playing': () => import('./lib/views/NowPlayingView.svelte'),
        'mini-player': () => import('./lib/components/MiniPlayer.svelte'),
        onboarding: () => import('./lib/views/OnboardingView.svelte'),
        equalizer: () => import('./lib/components/EqualizerModal.svelte'),
        shortcuts: () => import('./lib/components/ShortcutsModal.svelte'),
    };

    const loadedComponents = $state<Record<string, Component<any>>>({});
    const loadingKeys = new Set<string>();

    function ensureLoaded(key: string) {
        if (loadedComponents[key] || loadingKeys.has(key)) return;
        const loader = LAZY_LOADERS[key];
        if (!loader) return;
        loadingKeys.add(key);
        void loader()
            .then((mod) => {
                loadedComponents[key] = mod.default;
            })
            .catch(() => {
                loadingKeys.delete(key);
            });
    }

    let lastCollectionSection = $state<NavSection>('home');
    let shellArtworkUrl = $derived(resolveArtworkUrl(appStore.playback.currentTrack?.artworkId));
    let onboardingOpen = $derived(
        appStore.settingsReady && appStore.settings.onboardingVersion === 0,
    );
    let analyzeLabel = $derived(
        appStore.lyricsAnalyzeStage === 'searching'
            ? 'Buscando letra de referencia…'
            : appStore.lyricsAnalyzeStage === 'preparing'
              ? 'Preparando el motor de letras…'
              : appStore.lyricsAnalyzeStage === 'listening'
                ? 'Escuchando la canción…'
                : appStore.lyricsAnalyzeStage === 'aligning'
                  ? 'Alineando la letra a la voz…'
                  : 'Analizando la canción…',
    );
    let analyzeSeconds = $state(0);

    $effect(() => {
        if (!appStore.lyricsAligningPath) {
            analyzeSeconds = 0;
            return;
        }
        const startedAt = performance.now();
        analyzeSeconds = 0;
        const timer = setInterval(() => {
            analyzeSeconds = Math.floor((performance.now() - startedAt) / 1000);
        }, 1000);
        return () => clearInterval(timer);
    });

    // Android back: close the top-most overlay, then the mounted view's own detail,
    // then step back to Inicio. Returns false at the root so MainActivity sends the app
    // to the background instead of finishing it.
    function handleBack(): boolean {
        if (onboardingOpen) {
            appStore.runViewBack();
            return true;
        }
        if (appStore.contextMenuTrack) appStore.closeTrackContextMenu();
        else if (appStore.searchOpen) appStore.searchOpen = false;
        else if (appStore.shortcutsModalOpen) appStore.shortcutsModalOpen = false;
        else if (appStore.eqModalOpen) appStore.eqModalOpen = false;
        else if (appStore.queueDrawerOpen) appStore.queueDrawerOpen = false;
        else if (appStore.miniPlayerMode) appStore.leaveMiniPlayer();
        // The mounted view closes its own detail panes before any section change.
        else if (appStore.runViewBack()) return true;
        else if (appStore.activeSection === 'now-playing') exitNowPlaying();
        else if (appStore.activeSection === 'settings') appStore.setSection(lastCollectionSection);
        else if (appStore.activeSection !== 'home') appStore.setSection('home');
        else return false;
        return true;
    }

    onMount(() => {
        appStore.setSection('home');
        void appStore.init();
        (window as unknown as { __dpBack?: () => boolean }).__dpBack = handleBack;
    });

    onDestroy(() => {
        appStore.destroy();
    });

    $effect(() => {
        const sec = appStore.activeSection;
        if (sec !== 'home') ensureLoaded(sec);
        if (sec !== 'now-playing' && sec !== 'settings') {
            lastCollectionSection = sec;
        }
    });

    $effect(() => {
        if (appStore.miniPlayerMode) ensureLoaded('mini-player');
        if (onboardingOpen) ensureLoaded('onboarding');
        if (appStore.eqModalOpen) ensureLoaded('equalizer');
        if (appStore.shortcutsModalOpen) ensureLoaded('shortcuts');
    });

    $effect(() => {
        void appStore.effectiveTheme;
        void appStore.themePresetId;
        void appStore.activeAccentColor;
        void appStore.dynamicAccentPalette;
        void appStore.ambientAccentOverride;
        void appStore.coverStyle;
        void appStore.settings.liteMode;
        appStore.applyThemeToDom();
    });

    function toggleSettings() {
        if (appStore.activeSection === 'settings') {
            appStore.setSection(lastCollectionSection);
        } else {
            appStore.setSection('settings');
        }
    }

    function exitNowPlaying() {
        // Reverse cover flight: the hero's rect rides back down to the footer cover.
        const hero = document.querySelector('.hero-cover');
        appStore.coverReturnRect = hero ? hero.getBoundingClientRect() : null;
        appStore.setSection(lastCollectionSection);
    }

    function handleGlobalKeydown(e: KeyboardEvent) {
        if (onboardingOpen) {
            if (e.key === 'Escape' && !e.defaultPrevented) {
                e.preventDefault();
                appStore.runViewBack();
            }
            return;
        }
        const target = e.target as HTMLElement | null;
        const tag = target?.tagName;
        if (
            tag === 'INPUT' ||
            tag === 'TEXTAREA' ||
            tag === 'SELECT' ||
            target?.isContentEditable
        ) {
            return;
        }

        // Titlebar owns Ctrl/Cmd+K while the collection shell is mounted. From Now Playing
        // or the mini player, return to the collection with the search field open.
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
            if (!appStore.miniPlayerMode && appStore.activeSection !== 'now-playing') return;
            e.preventDefault();
            appStore.openLibrarySearch(lastCollectionSection);
            return;
        }

        if (e.key === 'Escape') {
            if (appStore.contextMenuTrack) {
                appStore.closeTrackContextMenu();
            } else if (appStore.shortcutsModalOpen) {
                appStore.shortcutsModalOpen = false;
            } else if (appStore.eqModalOpen) {
                appStore.eqModalOpen = false;
            } else if (appStore.queueDrawerOpen) {
                appStore.queueDrawerOpen = false;
            } else if (appStore.miniPlayerMode) {
                appStore.leaveMiniPlayer();
            } else if (appStore.activeSection === 'now-playing') {
                exitNowPlaying();
            } else if (appStore.activeSection === 'settings') {
                appStore.setSection(lastCollectionSection);
            }
            return;
        }

        if (e.code === 'Space' && !e.ctrlKey && !e.metaKey && !e.altKey) {
            // A focused control keeps Space: its own keydown/click owns the key.
            if (
                e.repeat ||
                e.defaultPrevented ||
                target?.closest(
                    'button, [role="button"], [role="slider"], [role="switch"], [role="menuitem"], [role="tab"]',
                )
            ) {
                return;
            }
            e.preventDefault();
            void appStore.togglePlayPause();
            return;
        }

        if ((e.ctrlKey || e.metaKey) && e.key === 'ArrowRight') {
            e.preventDefault();
            void appStore.nextTrack(true);
            return;
        }

        if ((e.ctrlKey || e.metaKey) && e.key === 'ArrowLeft') {
            e.preventDefault();
            void appStore.prevTrack();
            return;
        }

        if (e.shiftKey && !e.ctrlKey && !e.metaKey && e.key === 'ArrowRight') {
            e.preventDefault();
            void appStore.seek(appStore.playback.positionMs + 10_000);
            return;
        }

        if (e.shiftKey && !e.ctrlKey && !e.metaKey && e.key === 'ArrowLeft') {
            e.preventDefault();
            void appStore.seek(appStore.playback.positionMs - 10_000);
            return;
        }

        if (e.key === '?' || (e.shiftKey && e.key === '/')) {
            e.preventDefault();
            appStore.shortcutsModalOpen = !appStore.shortcutsModalOpen;
            return;
        }

        if (e.ctrlKey || e.metaKey || e.altKey) return;

        const lower = e.key.toLowerCase();
        if (lower === 'm') {
            e.preventDefault();
            void appStore.toggleMute();
        } else if (lower === 'l') {
            e.preventDefault();
            appStore.openNowPlaying('lyrics');
        } else if (lower === 'f') {
            e.preventDefault();
            if (appStore.activeSection === 'now-playing') {
                exitNowPlaying();
            } else {
                appStore.openNowPlaying();
            }
        } else if (lower === 'e') {
            e.preventDefault();
            appStore.eqModalOpen = !appStore.eqModalOpen;
        }
    }
</script>

<svelte:window onkeydown={handleGlobalKeydown} />

<Tooltip.Provider delayDuration={150}>
    {#if appStore.miniPlayerMode}
        {@const MiniPlayerComp = loadedComponents['mini-player']}
        {#if MiniPlayerComp}
            <MiniPlayerComp />
        {/if}
    {:else if appStore.activeSection === 'now-playing'}
        {@const NowPlayingComp = loadedComponents['now-playing']}
        {#if NowPlayingComp}
            <NowPlayingComp onBack={exitNowPlaying} />
        {/if}
    {:else}
        <div class="app-shell" class:android-ua={isAndroidUA} inert={onboardingOpen}>
            <!-- Live GPU-upscaled ambient bloom across the entire shell (behind rail, header & footer). -->
            <BloomCanvas
                artworkSrc={shellArtworkUrl}
                intensity="subtle"
                bloomIntensity={appStore.settings.bloomIntensity ?? 'intense'}
                bloomStyle={appStore.settings.bloomStyle ?? 'bokeh'}
                class="shell-bloom"
            />

            {#if appStore.errorMessage}
                <div class="error-banner" role="alert">
                    <span class="truncate">{appStore.errorMessage}</span>
                    <button
                        class="dismiss-btn"
                        onclick={() => {
                            appStore.errorMessage = null;
                        }}
                    >
                        Cerrar
                    </button>
                </div>
            {/if}

            <div class="workspace">
                <Titlebar onToggleSettings={toggleSettings} />
                <main class="main-stage" class:bleed-top={appStore.activeSection === 'home'}>
                    {#key appStore.activeSection}
                        <div class="stage-view dp-view-enter">
                            {#if appStore.activeSection === 'home'}
                                <HomeView />
                            {:else if appStore.activeSection === 'settings'}
                                {@const SettingsComp = loadedComponents['settings']}
                                {#if SettingsComp}
                                    <SettingsComp
                                        onClose={() => appStore.setSection(lastCollectionSection)}
                                    />
                                {/if}
                            {:else}
                                {@const SectionComp = loadedComponents[appStore.activeSection]}
                                {#if SectionComp}
                                    <SectionComp />
                                {/if}
                            {/if}
                        </div>
                    {/key}
                </main>

                <QueueDrawer />
            </div>

            <PlaybackBar mode="collection" />
            <MobileBottomNav />
            <EcosystemPill />
        </div>
    {/if}

    {#if onboardingOpen}
        {@const OnboardingComp = loadedComponents['onboarding']}
        {#if OnboardingComp}
            <OnboardingComp />
        {/if}
    {/if}

    {#if loadedComponents['equalizer']}
        {@const EqualizerComp = loadedComponents['equalizer']}
        <EqualizerComp />
    {/if}
    {#if loadedComponents['shortcuts']}
        {@const ShortcutsComp = loadedComponents['shortcuts']}
        <ShortcutsComp />
    {/if}
    <TrackContextMenu />

    {#if appStore.libraryBusy}
        <div class="index-banner" role="status" aria-live="polite">
            <span class="index-spinner" aria-hidden="true"></span>
            <span class="truncate">
                {appStore.statusMessage ??
                    (appStore.isIndexing ? 'Escaneando la biblioteca…' : 'Cargando biblioteca…')}
            </span>
        </div>
    {/if}

    {#if appStore.lyricsAligningPath}
        <div
            class="analysis-pill"
            class:no-track={!appStore.playback.currentTrack}
            role="status"
            aria-live="polite"
        >
            <span class="analysis-spinner" aria-hidden="true"></span>
            <span class="analysis-label">{analyzeLabel}</span>
            {#if analyzeSeconds > 0}
                <span class="analysis-elapsed tabular-num">{analyzeSeconds} s</span>
            {/if}
            <span class="analysis-track" aria-hidden="true">
                <span class="analysis-fill"></span>
            </span>
        </div>
    {/if}

    {#if appStore.toastMessage}
        <div
            class="toast-pill"
            class:no-track={!appStore.playback.currentTrack}
            role="status"
            aria-live="polite"
        >
            <span>{appStore.toastMessage}</span>
            {#if appStore.toastActionLabel}
                <button class="toast-action" onclick={() => appStore.runToastAction()}>
                    {appStore.toastActionLabel}
                </button>
            {/if}
        </div>
    {/if}
</Tooltip.Provider>

<style>
    .app-shell {
        position: relative;
        isolation: isolate;
        width: 100%;
        max-width: 100%;
        min-width: 0;
        height: 100%;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        overflow-x: clip;
        /* One ambient wash behind every pane; the chrome strip takes the same hue
           instead of reading as a black bar above the content. */
        background:
            linear-gradient(
                180deg,
                color-mix(in oklab, var(--ambient) 58%, transparent) 0%,
                color-mix(in oklab, var(--ambient) 22%, transparent) 76px,
                transparent 168px
            ),
            radial-gradient(90% 55% at 15% 0%, var(--ambient-soft), transparent 70%),
            radial-gradient(70% 45% at 95% 5%, color-mix(in oklab, var(--ambient-2) 45%, transparent), transparent 70%),
            var(--bg-primary);
        transition: background-color var(--dur-slow) var(--ease-out-quart);
    }

    .app-shell :global(.shell-bloom) {
        z-index: -1;
    }

    .workspace {
        position: relative; /* anchors the queue drawer overlay */
        flex: 1;
        min-height: 0;
        min-width: 0;
        max-width: 100%;
        display: flex;
        overflow: hidden;
        overflow-x: clip;
    }

    .app-shell.android-ua {
        --chrome-top: var(--safe-top);
    }

    /* The canvas breathes the playing cover's colour: a static wash, no blur, no repaint per frame. */
    .main-stage {
        flex: 1;
        min-width: 0;
        max-width: 100%;
        height: 100%;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        overflow-x: clip;
        padding-top: var(--chrome-top);
        background: transparent;
    }

    .main-stage.bleed-top {
        padding-top: 0;
    }

    /* Desktop: the view owns its top edge so its surface reaches the window frame
       and the controls float over it; the reserved chrome strip was the black bar. */
    @media (min-width: 769px) {
        .main-stage,
        .main-stage.bleed-top {
            padding-top: 0;
        }
    }

    @media (max-width: 768px) {
        .main-stage,
        .main-stage.bleed-top {
            padding-top: var(--safe-top);
        }
    }

    .stage-view {
        flex: 1;
        min-height: 0;
        min-width: 0;
        height: 100%;
        width: 100%;
        max-width: 100%;
        overflow: hidden;
        overflow-x: clip;
    }

    .error-banner {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding: 7px 16px;
        background: var(--color-danger-soft);
        border-bottom: 1px solid var(--color-danger-border);
        color: var(--color-danger-text);
        font-size: 12.5px;
        flex-shrink: 0;
    }

    .dismiss-btn {
        font-size: 12px;
        font-weight: 600;
        color: inherit;
        padding: 2px 8px;
        border-radius: var(--radius-sm);
    }

    .dismiss-btn:hover {
        background: var(--color-danger-hover);
    }

    /* Bottom-right card: legible over any content and clear of the transport. */
    .toast-pill {
        position: fixed;
        right: 24px;
        bottom: calc(var(--footer-height) + 16px);
        z-index: 260;
        max-width: min(400px, calc(100vw - 48px));
        padding: 12px 16px;
        border-radius: 14px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-strong);
        color: var(--text-primary);
        font-size: 13.5px;
        font-weight: 500;
        line-height: 1.45;
        box-shadow: var(--shadow-lg);
        pointer-events: none;
        animation: dp-toast-in 180ms var(--ease-out-quart) both;
        display: flex;
        align-items: center;
        gap: 10px;
    }

    @keyframes dp-toast-in {
        from {
            opacity: 0;
            transform: translate3d(0, 10px, 0);
        }
    }

    /* Only the undo button is clickable; the pill must not block the UI underneath. */
    .toast-action {
        pointer-events: auto;
        color: var(--accent-text);
        font-weight: 600;
        padding: 2px 4px;
    }

    /* In-progress lyric analysis: coarse stage + indeterminate bar. It never
       claims a percentage because the backend does not report one yet. */
    .analysis-pill {
        position: fixed;
        right: 24px;
        bottom: calc(var(--footer-height) + 84px);
        z-index: 259;
        display: flex;
        align-items: center;
        gap: 10px;
        max-width: min(400px, calc(100vw - 48px));
        padding: 12px 16px;
        border-radius: 14px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-strong);
        color: var(--text-primary);
        font-size: 13px;
        font-weight: 500;
        box-shadow: var(--shadow-lg);
        pointer-events: none;
        animation: analysis-in 200ms var(--ease-out-quart) both;
    }

    .analysis-label {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .analysis-elapsed {
        flex-shrink: 0;
        min-width: 2.6ch;
        text-align: right;
        color: var(--text-muted);
        font-size: 11.5px;
    }

    .analysis-spinner {
        width: 12px;
        height: 12px;
        flex-shrink: 0;
        border: 2px solid color-mix(in srgb, var(--accent-color) 26%, transparent);
        border-top-color: var(--accent-color);
        border-radius: 50%;
        animation: index-spin 800ms linear infinite;
    }

    .analysis-track {
        position: relative;
        width: 54px;
        height: 3px;
        flex-shrink: 0;
        border-radius: 999px;
        overflow: hidden;
        background: color-mix(in srgb, var(--text-muted) 22%, transparent);
    }

    .analysis-fill {
        position: absolute;
        inset: 0 auto 0 0;
        width: 38%;
        border-radius: inherit;
        background: var(--accent-color);
        animation: analysis-sweep 1400ms ease-in-out infinite;
    }

    @keyframes analysis-in {
        from {
            opacity: 0;
            transform: translate3d(0, 8px, 0);
        }
    }

    @keyframes analysis-sweep {
        0% {
            transform: translateX(-110%);
        }
        100% {
            transform: translateX(300%);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .analysis-fill {
            animation: none;
            width: 100%;
            opacity: 0.5;
        }
    }

    @media (max-width: 768px) {
        .analysis-pill {
            left: 12px;
            right: 12px;
            max-width: none;
            bottom: calc(
                var(--mobile-nav-height) + var(--mobile-mini-bar-height) + var(--safe-bottom) + 76px
            );
        }

        .toast-pill {
            left: 12px;
            right: 12px;
            max-width: none;
            bottom: calc(
                var(--mobile-nav-height) + var(--mobile-mini-bar-height) + var(--safe-bottom) + 12px
            );
        }

        /* With no track there is no mini bar: don't reserve its height. */
        .toast-pill.no-track {
            bottom: calc(var(--mobile-nav-height) + var(--safe-bottom) + 12px);
        }

        .analysis-pill.no-track {
            bottom: calc(var(--mobile-nav-height) + var(--safe-bottom) + 76px);
        }
    }

    .index-banner {
        position: fixed;
        top: calc(env(safe-area-inset-top, 0px) + 12px);
        left: 50%;
        transform: translateX(-50%);
        z-index: 260;
        display: flex;
        align-items: center;
        gap: 10px;
        max-width: min(440px, calc(100vw - 32px));
        padding: 11px 16px;
        border-radius: 14px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-strong);
        color: var(--text-primary);
        font-size: 13px;
        font-weight: 500;
        line-height: 1.4;
        box-shadow: var(--shadow-lg);
        pointer-events: none;
    }

    /* Below the mobile chrome instead of over the page title. */
    @media (max-width: 768px) {
        .index-banner {
            top: calc(env(safe-area-inset-top, 0px) + 56px);
            left: 12px;
            right: 12px;
            max-width: none;
            transform: none;
        }
    }

    .index-spinner {
        width: 12px;
        height: 12px;
        flex-shrink: 0;
        border: 2px solid color-mix(in srgb, var(--accent-color) 26%, transparent);
        border-top-color: var(--accent-color);
        border-radius: 50%;
        animation: index-spin 800ms linear infinite;
    }

    @keyframes index-spin {
        to {
            transform: rotate(360deg);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .index-spinner {
            animation-duration: 2400ms;
        }
    }
</style>
