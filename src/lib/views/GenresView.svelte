<script lang="ts">
    import { createVirtualizer } from '@tanstack/svelte-virtual';
    import { ArrowLeft, ChevronRight, Play, Search, Shuffle, Tag } from 'lucide-svelte';
    import { untrack } from 'svelte';
    import { onDestroy } from 'svelte';
    import AlbumCard from '../components/AlbumCard.svelte';
    import EmptyState from '../components/EmptyState.svelte';
    import TrackRow from '../components/TrackRow.svelte';
    import { mobileViewport } from '../mobile.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Album, Track } from '../types';

    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

    let selectedAlbumKey = $state<string | null>(null);
    let mobileDetailOpen = $state(Boolean(appStore.selectedGenreName));
    let isMobile = $derived(mobileViewport.current);

    // Android back: genre detail -> genre list, matching the mobile back bar.
    const viewBack = (): boolean => {
        if (!mobileDetailOpen || !isMobile) return false;
        mobileDetailOpen = false;
        selectedAlbumKey = null;
        return true;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => appStore.clearViewBack(viewBack));
    let trackScrollEl = $state<HTMLDivElement | null>(null);

    let genres = $derived(appStore.filteredGenres);

    let selectedGenre = $derived<string | null>(
        appStore.selectedGenreName &&
            genres.some((g) => g.name === appStore.selectedGenreName)
            ? appStore.selectedGenreName
            : null,
    );

    let genreAlbums = $derived.by<Album[]>(() => {
        if (!selectedGenre) return appStore.filteredAlbums;
        const target = selectedGenre.toLowerCase();
        return appStore.filteredAlbums.filter((a) =>
            a.genres.some((g) => g.toLowerCase() === target),
        );
    });

    $effect(() => {
        if (selectedAlbumKey && !genreAlbums.some((a) => a.albumKey === selectedAlbumKey)) {
            selectedAlbumKey = null;
        }
    });

    // Sort the whole library once per library change, not per search keystroke.
    let sortedLibrary = $derived.by<Track[]>(() =>
        [...appStore.tracks].sort((a, b) => {
            const albCmp = collator.compare(a.albumTitle, b.albumTitle);
            if (albCmp !== 0) return albCmp;
            if (a.discNumber !== b.discNumber) return a.discNumber - b.discNumber;
            if (a.trackNumber !== b.trackNumber) return a.trackNumber - b.trackNumber;
            return collator.compare(a.title, b.title);
        }),
    );

    let visibleTracks = $derived.by<Track[]>(() => {
        // Skip while the tracks pane is off-screen on mobile.
        if (isMobile && !mobileDetailOpen) return [];
        if (selectedAlbumKey && !appStore.searchQuery.trim()) {
            const albumList = appStore.tracksByAlbumKey.get(selectedAlbumKey) ?? [];
            if (!selectedGenre) return albumList;
            const target = selectedGenre.toLowerCase();
            return albumList.filter((t) => t.genres.some((g) => g.toLowerCase() === target));
        }

        let list = sortedLibrary;
        if (appStore.searchQuery.trim()) {
            const ids = new Set(appStore.filteredTracks.map((t) => t.id));
            list = list.filter((t) => ids.has(t.id));
        }
        if (selectedGenre) {
            const target = selectedGenre.toLowerCase();
            list = list.filter((t) => t.genres.some((g) => g.toLowerCase() === target));
        }
        if (selectedAlbumKey) {
            list = list.filter((t) => t.albumKey === selectedAlbumKey);
        }
        return list;
    });

    const trackVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => trackScrollEl,
        estimateSize: () => (isMobile ? 54 : 44),
        overscan: 6,
    });

    let lastTrackCount = -1;
    let lastTrackScrollEl: HTMLDivElement | null = null;
    let lastMobile = false;

    $effect(() => {
        const count = visibleTracks.length;
        const el = trackScrollEl;
        const mobile = isMobile;
        if (count === lastTrackCount && el === lastTrackScrollEl && mobile === lastMobile) return;
        lastTrackCount = count;
        lastTrackScrollEl = el;
        lastMobile = mobile;
        untrack(() => {
            $trackVirtualizer.setOptions({
                count,
                getScrollElement: () => el,
                estimateSize: () => (mobile ? 54 : 44),
            });
            $trackVirtualizer.measure();
        });
    });

    function selectGenre(name: string | null, openDetail = true) {
        appStore.selectedGenreName = name;
        selectedAlbumKey = null;
        if (openDetail) mobileDetailOpen = true;
    }
</script>

<section class="split-3" class:mobile-detail={mobileDetailOpen}>
    <!-- Pane 1: Genres -->
    <div class="pane pane-side pane-genres">
        <div class="pane-head">
            <div class="head-left">
                <span class="pane-kicker">Tu música <span class="pane-index">04</span></span>
                <div class="title-row">
                    <h1 class="pane-title">Géneros</h1>
                    <span class="pane-count tabular-num">{genres.length}</span>
                </div>
            </div>
            <button
                class="mobile-search-trigger"
                aria-label="Buscar en la biblioteca"
                onclick={() => (appStore.searchOpen = true)}
            >
                <Search size={20} />
            </button>
        </div>

        <div class="pane-scroll">
            {#if genres.length === 0 && !appStore.libraryBusy}
                <div class="empty-genres">
                    <EmptyState
                        title="Todavía no hay géneros"
                        description="Agrega una carpeta de música y Ciacco agrupará tus canciones por género."
                        onaction={() => appStore.setSection('folders')}
                    >
                        {#snippet icon()}
                            <Tag size={30} strokeWidth={1.3} />
                        {/snippet}
                    </EmptyState>
                </div>
            {:else}
                <button
                    class="list-row atomic-rise"
                    style="--i:0;"
                    class:selected={selectedGenre === null}
                    onclick={() => selectGenre(null)}
                >
                    <span class="truncate">Todos los géneros</span>
                    <span class="row-right">
                        <span class="row-count tabular-num">{genres.length}</span>
                        <ChevronRight size={15} class="mobile-chevron" />
                    </span>
                </button>

                {#each genres as genre, i (genre.name)}
                    <button
                        class="list-row atomic-rise"
                        style="--i:{Math.min(i + 1, 9)};"
                        class:selected={selectedGenre === genre.name}
                        onclick={() => selectGenre(genre.name)}
                        ondblclick={() => {
                            selectGenre(genre.name);
                            const target = genre.name.toLowerCase();
                            const list = appStore.tracks.filter((t) =>
                                t.genres.some((g) => g.toLowerCase() === target),
                            );
                            if (list.length > 0) void appStore.playTracks(list, 0);
                        }}
                    >
                        <span class="truncate">{genre.name}</span>
                        <span class="row-right">
                            <span class="row-count tabular-num">{genre.trackCount}</span>
                            <ChevronRight size={15} class="mobile-chevron" />
                        </span>
                    </button>
                {/each}
            {/if}
        </div>
    </div>

    <!-- Mobile drill-down back bar -->
    <div class="mobile-back-bar">
        <button
            class="mobile-back-btn"
            onclick={() => {
                mobileDetailOpen = false;
                selectedAlbumKey = null;
            }}
        >
            <ArrowLeft size={18} />
            <span>Géneros</span>
        </button>
        <span class="mobile-detail-title truncate">{selectedGenre ?? 'Todos los géneros'}</span>
    </div>

    <!-- Pane 2: Albums -->
    <div class="pane pane-center pane-albums">
        <div class="pane-head">
            <span class="pane-title">Álbumes</span>
            <span class="pane-count tabular-num">{genreAlbums.length}</span>
            {#if selectedAlbumKey}
                <button
                    class="clear-filter"
                    onclick={() => {
                        selectedAlbumKey = null;
                    }}
                >
                    Mostrar todo
                </button>
            {/if}
        </div>

        <div class="pane-scroll album-grid-wrap">
            <!-- Hidden on phones until a genre opens: don't mount the whole library. -->
            {#if !isMobile || mobileDetailOpen}
                {#if genreAlbums.length === 0}
                    <div class="empty-inline">No hay álbumes en este género.</div>
                {:else}
                    <div class="album-grid">
                        {#each genreAlbums as album (album.albumKey)}
                            <AlbumCard
                                {album}
                                selected={selectedAlbumKey === album.albumKey}
                                onopen={() => {
                                    selectedAlbumKey =
                                        selectedAlbumKey === album.albumKey ? null : album.albumKey;
                                }}
                            />
                        {/each}
                    </div>
                {/if}
            {/if}
        </div>
    </div>

    <!-- Pane 3: Virtualized Tracks -->
    <div class="pane pane-side pane-right">
        <div class="pane-head">
            <span class="pane-title">Canciones</span>
            <span class="pane-count tabular-num">{visibleTracks.length}</span>
            {#if visibleTracks.length > 0}
                <div class="head-actions">
                    <button
                        class="mini-btn accent-transition"
                        onclick={() => void appStore.playTracks(visibleTracks, 0)}
                    >
                        <Play size={12} fill="currentColor" />
                        <span>Reproducir</span>
                    </button>
                    <button
                        class="mini-icon"
                        title="Aleatorio"
                        aria-label="Reproducir canciones en aleatorio"
                        onclick={() => appStore.shufflePlay(visibleTracks)}
                    >
                        <Shuffle size={13} />
                    </button>
                </div>
            {/if}
        </div>

        {#if visibleTracks.length === 0}
            <div class="empty-inline">No se encontraron canciones.</div>
        {:else}
            <div bind:this={trackScrollEl} class="virtual-track-scroll">
                <div
                    class="virtual-track-inner"
                    style="height: {$trackVirtualizer.getTotalSize()}px;"
                >
                    {#each $trackVirtualizer.getVirtualItems().filter((r) => r.index < visibleTracks.length) as row (row.key)}
                        {@const track = visibleTracks[row.index]}
                        <TrackRow
                            virtualized
                            {track}
                            index={row.index}
                            list={visibleTracks}
                            number={track.trackNumber > 0 ? track.trackNumber : row.index + 1}
                            isCurrent={appStore.playback.currentTrack?.id === track.id}
                            paused={!appStore.playback.isPlaying || appStore.playback.isPaused}
                            style="height: {row.size}px; transform: translate3d(0, {row.start}px, 0);"
                        />
                    {/each}
                </div>
            </div>
        {/if}
    </div>
</section>

<style>
    .split-3 {
        display: grid;
        grid-template-columns: 240px minmax(260px, 1.05fr) minmax(290px, 1.35fr);
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    .pane {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-width: 0;
        overflow: hidden;
    }

    .pane-side {
        background: var(--bg-side-pane);
    }

    .pane-right {
        background: var(--bg-side-pane);
    }

    .pane-center {
        background: transparent;
    }

    /* Desktop: each column reaches the window frame; controls float over the content. */
    @media (min-width: 769px) {
        .pane {
            padding-top: var(--chrome-top);
        }
    }

    .pane-head {
        position: relative;
        display: flex;
        align-items: baseline;
        gap: 8px;
        padding: 15px 16px 11px;
        flex-shrink: 0;
    }

    .pane-head::after {
        content: '';
        position: absolute;
        left: 16px;
        right: 16px;
        bottom: 0;
        height: 1px;
        background: var(--border-subtle);
    }

    .head-left {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .pane-kicker {
        display: inline-flex;
        align-items: baseline;
        gap: 7px;
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .pane-index {
        font-family: var(--font-display);
        font-style: italic;
        font-size: 12px;
        letter-spacing: 0;
    }

    .title-row {
        display: flex;
        align-items: baseline;
        gap: 8px;
        min-width: 0;
    }

    .pane-count {
        font-family: var(--font-display);
        font-style: italic;
        font-size: 13.5px;
        color: var(--text-muted);
    }

    .pane-title {
        font-size: 21px;
        font-weight: 700;
        letter-spacing: -0.028em;
        line-height: 1.1;
        color: var(--text-primary);
    }

    .pane-albums .pane-title,
    .pane-right .pane-title {
        font-size: 16px;
        letter-spacing: -0.02em;
    }

    /* All three rules sit on one line; sub-panes tuck their heads to the masthead row. */
    @media (min-width: 769px) {
        .pane-head {
            min-height: 70px;
        }

        .pane-albums .pane-head,
        .pane-right .pane-head {
            align-items: flex-end;
        }
    }

    .clear-filter {
        margin-left: auto;
        font-size: 11.5px;
        color: var(--accent-text);
        padding: 2px 6px;
        border-radius: var(--radius-sm);
    }

    .clear-filter:hover {
        background: var(--accent-color-subtle);
    }

    .head-actions {
        margin-left: auto;
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .mini-btn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        padding: 4px 10px;
        border-radius: 999px;
        background: var(--accent-color);
        color: var(--color-on-accent, #ffffff);
        font-size: 11.5px;
        font-weight: 600;
    }

    .mini-btn:hover {
        background: var(--accent-color-hover);
    }

    .mini-icon {
        width: 26px;
        height: 26px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
    }

    .mini-icon:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .pane-scroll {
        flex: 1;
        overflow-y: auto;
        padding: 0 8px 14px;
    }

    .list-row {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        padding: 6px 8px;
        border-radius: var(--radius-sm);
        font-size: 13px;
        color: var(--text-primary);
        text-align: left;
    }

    .list-row:hover {
        background: var(--bg-hover);
    }

    .list-row.selected {
        background: var(--accent-color-muted);
        color: var(--accent-text);
        font-weight: 600;
    }

    .row-count {
        font-family: var(--font-display);
        font-style: italic;
        font-size: 12.5px;
        color: var(--text-muted);
        flex-shrink: 0;
    }

    .album-grid-wrap {
        padding: 4px 16px 18px;
    }

    .album-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(122px, 1fr));
        gap: 16px 14px;
    }

    /* Atomic entrance: the shelf settles card by card. */
    .album-grid > :global(*) {
        animation: dp-rise-in 420ms var(--ease-out-quart) backwards;
        animation-delay: 60ms;
    }

    .album-grid > :global(:nth-child(2)) { animation-delay: 92ms; }
    .album-grid > :global(:nth-child(3)) { animation-delay: 124ms; }
    .album-grid > :global(:nth-child(4)) { animation-delay: 156ms; }
    .album-grid > :global(:nth-child(5)) { animation-delay: 188ms; }
    .album-grid > :global(:nth-child(6)) { animation-delay: 220ms; }
    .album-grid > :global(:nth-child(7)) { animation-delay: 252ms; }
    .album-grid > :global(:nth-child(n + 8)) { animation-delay: 284ms; }

    .virtual-track-scroll {
        flex: 1;
        overflow-y: auto;
        position: relative;
        overflow-anchor: none;
        contain: strict;
        padding: 0 8px 14px;
    }

    .virtual-track-inner {
        position: relative;
        width: 100%;
    }

    .empty-inline {
        padding: 28px 12px;
        text-align: center;
        font-size: 12.5px;
        color: var(--text-muted);
    }

    .empty-genres {
        padding: 16px 8px;
    }

    .row-right {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        flex-shrink: 0;
    }

    .mobile-search-trigger,
    .mobile-back-bar,
    :global(.mobile-chevron) {
        display: none;
    }

    @media (max-width: 768px) {
        .pane-genres .pane-head {
            align-items: center;
            padding: 16px 16px 12px;
        }

        .pane-genres .pane-title {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
            line-height: 1.05;
        }

        .pane-genres .pane-kicker {
            display: none;
        }

        .mobile-search-trigger {
            display: grid;
            place-items: center;
            width: 44px;
            height: 44px;
            margin-left: auto;
            border-radius: 50%;
            color: var(--text-primary);
            flex-shrink: 0;
        }
        .split-3 {
            display: flex;
            flex-direction: column;
        }

        .split-3:not(.mobile-detail) .mobile-back-bar,
        .split-3:not(.mobile-detail) .pane-albums,
        .split-3:not(.mobile-detail) .pane-right {
            display: none;
        }

        .split-3.mobile-detail .pane-genres {
            display: none;
        }

        /* The revealed panes enter; back stays instant. */
        .split-3.mobile-detail .pane-albums,
        .split-3.mobile-detail .pane-right {
            animation: dp-view-enter 210ms var(--ease-out-quart) both;
        }

        .pane-genres {
            flex: 1;
            background: var(--bg-primary);
        }

        .list-row {
            min-height: 46px;
            padding: 8px 10px;
            font-size: 14px;
        }

        .empty-genres {
            padding: 0 16px;
        }

        .clear-filter {
            min-height: 44px;
        }

        :global(.mobile-chevron) {
            display: block;
            color: var(--text-muted);
        }

        .mobile-back-bar {
            display: flex;
            align-items: center;
            gap: 8px;
            padding: 4px 12px 4px 6px;
            background: var(--bg-side-pane);
            border-bottom: 1px solid var(--border-subtle);
            flex-shrink: 0;
        }

        .mobile-back-btn {
            display: inline-flex;
            align-items: center;
            gap: 6px;
            min-height: 44px;
            padding: 0 8px;
            color: var(--accent-text);
            font-size: 14px;
            font-weight: 500;
            flex-shrink: 0;
        }

        .mobile-detail-title {
            font-size: 14.5px;
            font-weight: 500;
            color: var(--text-primary);
            min-width: 0;
        }

        .pane-albums {
            height: auto;
            flex-shrink: 0;
            border-bottom: 1px solid var(--border-subtle);
        }

        .pane-albums .pane-head {
            padding: 10px 14px 4px;
        }

        .album-grid-wrap {
            overflow-x: auto;
            overflow-y: hidden;
            padding: 4px 12px 10px;
        }

        .album-grid {
            display: grid;
            grid-auto-flow: column;
            grid-auto-columns: 112px;
            grid-template-columns: none;
            gap: 10px;
        }

        .pane-right {
            flex: 1;
            min-height: 0;
            background: var(--bg-primary);
        }

        .pane-right .pane-head {
            padding: 10px 14px 6px;
        }

        .mini-btn {
            min-height: 44px;
            padding: 0 16px;
        }

        .mini-icon {
            width: 44px;
            height: 44px;
        }
    }
</style>
