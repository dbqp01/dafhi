<script lang="ts">
    import { createVirtualizer } from '@tanstack/svelte-virtual';
    import { Select } from 'bits-ui';
    import { onDestroy, tick, untrack } from 'svelte';
    import {
        ArrowLeft,
        Check,
        ChevronDown,
        Disc3,
        Play,
        Search,
        Shuffle,
    } from 'lucide-svelte';
    import { formatAlbumArtist, formatDuration, formatTrackArtist } from '../api';
    import AlbumCard from '../components/AlbumCard.svelte';
    import CoverArt from '../components/CoverArt.svelte';
    import EmptyState from '../components/EmptyState.svelte';
    import TrackRow from '../components/TrackRow.svelte';
    import { calibrateAccentTokens } from '../color';
    import { mobileViewport } from '../mobile.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Album, Track } from '../types';

    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

    type AlbumSort = 'title' | 'artist' | 'year' | 'dateAdded';
    let sortBy = $state<AlbumSort>('title');
    let mobileDetailOpen = $state(Boolean(appStore.selectedAlbumKey));
    let isMobile = $derived(mobileViewport.current);

    const sortItems: { value: AlbumSort; label: string }[] = [
        { value: 'title', label: 'Por título' },
        { value: 'artist', label: 'Por artista' },
        { value: 'year', label: 'Por año' },
        { value: 'dateAdded', label: 'Agregado recientemente' },
    ];

    let sortLabel = $derived(sortItems.find((i) => i.value === sortBy)?.label ?? 'Por título');

    let albums = $derived.by<Album[]>(() => {
        const list = [...appStore.filteredAlbums];
        // Format once per album instead of twice per comparison.
        const artistText =
            sortBy === 'artist'
                ? new Map(list.map((a): [Album, string] => [a, formatAlbumArtist(a)]))
                : null;
        list.sort((a, b) => {
            switch (sortBy) {
                case 'title':
                    return collator.compare(a.title, b.title);
                case 'artist':
                    return collator.compare(artistText!.get(a)!, artistText!.get(b)!);
                case 'year':
                    return (b.year || 0) - (a.year || 0) || collator.compare(a.title, b.title);
                case 'dateAdded':
                    return (b.dateAdded || 0) - (a.dateAdded || 0);
            }
        });
        return list;
    });

    let selectedAlbum = $derived<Album | null>(
        appStore.selectedAlbumKey
            ? albums.find((a) => a.albumKey === appStore.selectedAlbumKey) ?? albums[0] ?? null
            : albums[0] ?? null,
    );

    // O(1) lookup via pre-sorted Map in appStore
    let albumTracks = $derived<Track[]>(
        selectedAlbum ? appStore.tracksByAlbumKey.get(selectedAlbum.albumKey) ?? [] : [],
    );

    // The album being browsed sets the view's palette; playback chrome keeps the
    // playing cover's. Only an explicit selection (or an open mobile sheet) wins,
    // and an unresolved accent falls back to the global theme vars.
    let themedAlbum = $derived(
        selectedAlbum && appStore.selectedAlbumKey && !(isMobile && !mobileDetailOpen)
            ? selectedAlbum
            : null,
    );
    let viewAccent = $derived.by(() => {
        void appStore.accentRevision;
        if (!appStore.settings.followAlbumCoverColor) return null;
        return appStore.peekAccent(themedAlbum?.artworkId ?? null);
    });
    $effect(() => {
        const id = themedAlbum?.artworkId;
        if (id && appStore.settings.followAlbumCoverColor) void appStore.ensureAccent(id);
        // The shell wash takes the browsed album's hue; the GPU bloom stays the music's.
        appStore.ambientAccentOverride = viewAccent;
        return () => {
            appStore.ambientAccentOverride = null;
        };
    });
    let themeStyle = $derived.by(() => {
        const hex = viewAccent;
        if (!hex) return '';
        const mode = appStore.effectiveTheme;
        const t = calibrateAccentTokens(hex, mode, { isDynamicCover: true });
        return `--accent-color:${t.accent};--accent-color-hover:${t.accentHover};--accent-soft:${t.accentSoft};--accent-color-subtle:${t.accentSoft};--accent-color-muted:${t.accentMuted};--accent-ring:${t.accentRing};--color-on-accent:${t.onAccent};--accent-text:${t.accentText};--accent-gradient-end:${t.gradientEnd};`;
    });

    // Reordering motion: cards that survive the sort fly from their old spot,
    // newcomers settle in. One-shot, compositor-only, off under reduced motion.
    function changeSort(v: AlbumSort) {
        if (v === sortBy) return;
        const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
        const before = new Map<string, DOMRect>();
        if (!reduce && gridScroller) {
            for (const el of gridScroller.querySelectorAll<HTMLElement>(
                '.album-card[data-album-key]',
            )) {
                before.set(el.dataset.albumKey ?? '', el.getBoundingClientRect());
            }
        }
        sortBy = v;
        // Reordering the virtual rows resets the offset by hand.
        if (gridScroller) gridScroller.scrollTop = 0;
        if (reduce) return;
        void tick().then(() => {
            const cards =
                gridScroller?.querySelectorAll<HTMLElement>('.album-card[data-album-key]') ?? [];
            for (const el of cards) {
                const prev = before.get(el.dataset.albumKey ?? '');
                if (prev) {
                    const now = el.getBoundingClientRect();
                    const dx = prev.left - now.left;
                    const dy = prev.top - now.top;
                    if (Math.abs(dx) < 1 && Math.abs(dy) < 1) continue;
                    el.animate(
                        [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }],
                        { duration: 260, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
                    );
                } else {
                    el.animate(
                        [
                            { opacity: 0, transform: 'translate3d(0, 6px, 0)' },
                            { opacity: 1, transform: 'none' },
                        ],
                        { duration: 200, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
                    );
                }
            }
        });
    }

    // Row-based grid virtualization: one virtual item per row of covers, sized from the pane width.
    const ALBUM_MIN = 156;
    const CARD_EXTRA = 52; // cover→title gap, title, subtitle and card padding
    let gridScroller = $state<HTMLDivElement | null>(null);
    let detailCoverEl = $state<HTMLElement | null>(null);

    // Card → detail flight: a fixed clone of the hero cover travels above the
    // panes and lands on the real one underneath. The hero itself sits inside
    // .detail-pane's overflow clip, so animating it would only surface once it
    // crossed into the pane.
    let flightCleanup: (() => void) | null = null;
    onDestroy(() => flightCleanup?.());

    $effect(() => {
        const origin = appStore.albumFlipOrigin;
        const el = detailCoverEl;
        if (!origin || !el) return;
        appStore.albumFlipOrigin = null;
        if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
        const target = el.getBoundingClientRect();
        if (target.width < 1 || origin.width < 1) return;
        // On mobile the sheet is still sliding in when this runs: aim at its
        // settled spot, one frame's +28px away from the raw rect.
        const pane = el.closest('.detail-pane');
        const sheet = pane ? getComputedStyle(pane).transform : 'none';
        const sheetMatrix = sheet === 'none' ? null : new DOMMatrixReadOnly(sheet);
        const targetX = target.left - (sheetMatrix?.m41 ?? 0);
        const targetY = target.top - (sheetMatrix?.m42 ?? 0);
        const scale = origin.width / target.width;
        const dx = origin.left + origin.width / 2 - (targetX + target.width / 2);
        const dy = origin.top + origin.height / 2 - (targetY + target.height / 2);
        if (Math.abs(scale - 1) < 0.03 && Math.hypot(dx, dy) < 10) return;

        flightCleanup?.();
        const clone = el.cloneNode(true) as HTMLElement;
        clone.classList.remove('dp-cover-crossfade');
        clone.setAttribute('aria-hidden', 'true');
        Object.assign(clone.style, {
            position: 'fixed',
            left: `${targetX}px`,
            top: `${targetY}px`,
            width: `${target.width}px`,
            height: `${target.height}px`,
            margin: '0',
            zIndex: '9999',
            pointerEvents: 'none',
            willChange: 'transform',
        });
        // The clone may not have run the load fade yet; the artwork is already
        // decoded for the card, so show it outright.
        for (const img of clone.querySelectorAll('img')) img.style.opacity = '1';
        document.body.appendChild(clone);
        el.style.visibility = 'hidden';

        const anim = clone.animate(
            [
                {
                    transform: `translate3d(${dx.toFixed(1)}px, ${dy.toFixed(1)}px, 0) scale(${scale.toFixed(4)})`,
                },
                { transform: 'translate3d(0, 0, 0) scale(1)' },
            ],
            { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
        );
        let done = false;
        const cleanup = () => {
            if (done) return;
            done = true;
            anim.cancel();
            clone.remove();
            if (el.isConnected) el.style.visibility = '';
            if (flightCleanup === cleanup) flightCleanup = null;
        };
        flightCleanup = cleanup;
        anim.finished.then(cleanup, cleanup);
    });
    let gridWidth = $state(0);
    let colGap = $derived(isMobile ? 12 : 20);
    let rowGap = $derived(isMobile ? 16 : 24);
    let columns = $derived.by(() => {
        if (isMobile) return 2;
        if (gridWidth <= 0) return 4;
        return Math.max(1, Math.floor((gridWidth + colGap) / (ALBUM_MIN + colGap)));
    });
    let columnWidth = $derived(
        gridWidth > 0 ? (gridWidth - (columns - 1) * colGap) / columns : ALBUM_MIN,
    );
    let rowHeight = $derived(columnWidth + (isMobile ? 48 : CARD_EXTRA) + rowGap);
    let rowCount = $derived(Math.ceil(albums.length / columns));

    const gridVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => gridScroller,
        estimateSize: () => rowHeight,
        overscan: 4,
    });

    $effect(() => {
        const count = rowCount;
        const el = gridScroller;
        const rh = rowHeight;
        untrack(() => {
            $gridVirtualizer.setOptions({
                count,
                // count 0 unmounts the scroller, so disable to clear the retained scroll offset.
                enabled: count > 0,
                getScrollElement: () => el,
                estimateSize: () => rh,
            });
            $gridVirtualizer.measure();
        });
    });

    // Android back: close the mobile album detail before leaving the section.
    const viewBack = (): boolean => {
        if (!mobileDetailOpen || !selectedAlbum || !isMobile) return false;
        mobileDetailOpen = false;
        return true;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => appStore.clearViewBack(viewBack));
</script>

<section
    class="albums-split"
    class:mobile-detail={mobileDetailOpen && Boolean(selectedAlbum)}
    style={themeStyle}
>
    <!-- Left pane: Album cover grid -->
    <div class="grid-pane">
        <div class="pane-head">
            <div class="head-left">
                <span class="pane-kicker">Tu música <span class="pane-index">01</span></span>
                <div class="title-row">
                    <h1 class="pane-title">Álbumes</h1>
                    <span class="pane-count tabular-num">{albums.length}</span>
                </div>
            </div>

            <div class="head-right">
                <Select.Root
                    type="single"
                    value={sortBy}
                    items={sortItems}
                    onValueChange={(v) => changeSort(v as AlbumSort)}
                >
                    <Select.Trigger class="ciacco-select-trigger" aria-label="Ordenar álbumes">
                        <span>{sortLabel}</span>
                        <ChevronDown size={13} />
                    </Select.Trigger>
                    <Select.Portal>
                        <Select.Content class="ciacco-menu-content" sideOffset={4} align="end">
                            {#each sortItems as item (item.value)}
                                <Select.Item
                                    value={item.value}
                                    label={item.label}
                                    class="ciacco-menu-item"
                                >
                                    {#snippet children({ selected })}
                                        <span>{item.label}</span>
                                        {#if selected}
                                            <Check size={13} />
                                        {/if}
                                    {/snippet}
                                </Select.Item>
                            {/each}
                        </Select.Content>
                    </Select.Portal>
                </Select.Root>
                <button
                    class="mobile-search-trigger"
                    aria-label="Buscar en la biblioteca"
                    onclick={() => (appStore.searchOpen = true)}
                >
                    <Search size={20} />
                </button>
            </div>
        </div>

        {#if appStore.libraryBusy && albums.length === 0}
            <div class="skeleton-grid">
                {#each Array(12) as _, idx (idx)}
                    <div class="skeleton-card"></div>
                {/each}
            </div>
        {:else if albums.length === 0}
            <div class="empty-state">
                <EmptyState
                    title="Todavía no hay álbumes"
                    description="Agrega una carpeta de música para explorar tus álbumes."
                    onaction={() => appStore.setSection('folders')}
                >
                    {#snippet icon()}
                        <Disc3 size={34} strokeWidth={1.3} />
                    {/snippet}
                </EmptyState>
            </div>
        {:else}
            <div bind:this={gridScroller} class="grid-scroll">
                <div
                    class="virtual-inner"
                    bind:clientWidth={gridWidth}
                    style="height: {$gridVirtualizer.getTotalSize()}px;"
                >
                    {#each $gridVirtualizer.getVirtualItems().filter((r) => r.index < rowCount) as vrow (vrow.key)}
                        {@const rowAlbums = albums.slice(
                            vrow.index * columns,
                            vrow.index * columns + columns,
                        )}
                        <div
                            class="album-row"
                            style="height: {vrow.size}px; transform: translate3d(0, {vrow.start}px, 0); grid-template-columns: repeat({columns}, minmax(0, 1fr)); column-gap: {colGap}px;"
                        >
                            {#each rowAlbums as album (album.albumKey)}
                                <AlbumCard
                                    {album}
                                    selected={!isMobile && selectedAlbum?.albumKey === album.albumKey}
                                    onopen={(picked, coverRect) => {
                                        // Only a change of album remounts the hero (and flies).
                                        appStore.albumFlipOrigin =
                                            picked.albumKey !== selectedAlbum?.albumKey
                                                ? (coverRect ?? null)
                                                : null;
                                        appStore.selectedAlbumKey = picked.albumKey;
                                        mobileDetailOpen = true;
                                    }}
                                />
                            {/each}
                        </div>
                    {/each}
                </div>
            </div>
        {/if}
    </div>

    <!-- Right pane: Selected album tracklist -->
    <aside class="detail-pane">
        {#if selectedAlbum}
            <div class="mobile-back-bar">
                <button
                    class="mobile-back-btn"
                    onclick={() => {
                        mobileDetailOpen = false;
                    }}
                >
                    <ArrowLeft size={18} />
                    <span>Álbumes</span>
                </button>
            </div>
            {#key selectedAlbum.albumKey}
            <div class="album-hero">
                <div
                    class="album-hero-cover"
                    class:dp-cover-crossfade={!appStore.albumFlipOrigin}
                    bind:this={detailCoverEl}
                >
                    <CoverArt
                        artworkId={selectedAlbum.artworkId}
                        alt={selectedAlbum.title}
                        size={isMobile ? 184 : 96}
                        rounded={isMobile ? 'lg' : 'sm'}
                        shadow={isMobile ? 'lg' : 'none'}
                    />
                </div>
                <div class="hero-meta dp-view-enter">
                    <h2 class="truncate" title={selectedAlbum.title}>
                        {selectedAlbum.title || 'Álbum desconocido'}
                    </h2>
                    <div class="hero-artist truncate">{formatAlbumArtist(selectedAlbum)}</div>
                    <div class="hero-sub">
                        {#if selectedAlbum.year > 0}
                            <span class="tabular-num">{selectedAlbum.year}</span>
                        {/if}
                        <span class="tabular-num">
                            {albumTracks.length} {albumTracks.length === 1 ? 'canción' : 'canciones'}
                        </span>
                        {#if selectedAlbum.durationMs > 0}
                            <span class="tabular-num">{formatDuration(selectedAlbum.durationMs)}</span>
                        {/if}
                    </div>
                    <div class="hero-actions">
                        <button
                            class="play-btn accent-transition"
                            onclick={() => appStore.playAlbum(selectedAlbum)}
                        >
                            <Play size={13} fill="currentColor" />
                            <span>Reproducir</span>
                        </button>
                        <button
                            class="shuffle-btn"
                            onclick={() => appStore.playAlbum(selectedAlbum, true)}
                        >
                            <Shuffle size={13} />
                            <span>Aleatorio</span>
                        </button>
                    </div>
                </div>
            </div>
            {/key}

            {#key selectedAlbum.albumKey}
            <div class="detail-tracks">
                {#each albumTracks as track, i (`${track.id}-${i}`)}
                    {@const trackArtist = formatTrackArtist(track)}
                    <div class="track-enter" style="--i: {Math.min(i, 8)}">
                        <TrackRow
                            {track}
                            index={i}
                            list={albumTracks}
                            number={track.trackNumber > 0 ? track.trackNumber : i + 1}
                            isCurrent={appStore.playback.currentTrack?.id === track.id}
                            paused={!appStore.playback.isPlaying || appStore.playback.isPaused}
                            artistLine={trackArtist !== formatAlbumArtist(selectedAlbum)
                                ? trackArtist
                                : null}
                        />
                    </div>
                {/each}
            </div>
            {/key}
        {:else}
            <div class="empty-state">Elige un álbum para ver sus canciones.</div>
        {/if}
    </aside>
</section>

<style>
    .albums-split {
        display: grid;
        grid-template-columns: minmax(360px, 1.5fr) minmax(320px, 1fr);
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    .grid-pane {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-width: 0;
        overflow: hidden;
        /* Transparent: the shell wash (browsed album) and GPU bloom (playing cover)
           both show through, as before. */
        background: transparent;
    }

    .pane-head {
        position: relative;
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 12px;
        padding: 15px 20px 11px;
        flex-shrink: 0;
    }

    .pane-head::after {
        content: '';
        position: absolute;
        left: 20px;
        right: 20px;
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

    .pane-index,
    .pane-count {
        font-family: var(--font-display);
        font-style: italic;
        letter-spacing: 0;
        text-transform: none;
    }

    .pane-index {
        font-size: 12px;
    }

    .title-row {
        display: flex;
        align-items: baseline;
        gap: 8px;
        min-width: 0;
    }

    .pane-count {
        font-size: 14px;
        color: var(--text-muted);
    }

    .pane-title {
        font-size: 22px;
        font-weight: 700;
        letter-spacing: -0.028em;
        line-height: 1.1;
        color: var(--text-primary);
    }

    .grid-scroll {
        flex: 1;
        overflow-y: auto;
        padding: 4px 24px 26px;
    }

    .virtual-inner {
        position: relative;
        width: 100%;
    }

    .album-row {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        display: grid;
        align-items: start;
        contain: layout style;
        will-change: transform;
    }

    .detail-pane {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-width: 0;
        overflow: hidden;
        background: var(--bg-side-pane);
    }

    /* Desktop: both panes reach the window frame; the floating controls sit above. */
    @media (min-width: 769px) {
        .grid-pane,
        .detail-pane {
            padding-top: var(--chrome-top);
        }
    }

    .album-hero {
        display: flex;
        align-items: center;
        gap: 18px;
        padding: 22px 18px 18px;
        flex-shrink: 0;
    }

    /* The browsed sleeve sits on a small stack of printed backing layers. */
    .album-hero-cover {
        position: relative;
        isolation: isolate;
    }

    .album-hero-cover::before,
    .album-hero-cover::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: var(--cover-radius-sm);
        z-index: -1;
        transition: transform 420ms var(--ease-out-quart);
    }

    .album-hero-cover::before {
        background: color-mix(in oklab, var(--accent-color) 26%, transparent);
        transform: translate3d(6px, 7px, 0) rotate(1.8deg);
    }

    .album-hero-cover::after {
        border: 1px solid color-mix(in oklab, var(--text-primary) 13%, transparent);
        transform: translate3d(-4px, 9px, 0) rotate(-1.4deg);
    }

    @media (prefers-reduced-motion: no-preference) {
        .album-hero:hover .album-hero-cover::before {
            transform: translate3d(9px, 10px, 0) rotate(2.6deg);
        }

        .album-hero:hover .album-hero-cover::after {
            transform: translate3d(-6px, 12px, 0) rotate(-2deg);
        }
    }

    .hero-meta {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 3px;
        animation-delay: 30ms;
    }

    h2 {
        font-size: 20px;
        font-weight: 700;
        letter-spacing: -0.024em;
        line-height: 1.18;
        overflow-wrap: break-word;
        min-width: 0;
    }

    .hero-artist {
        font-size: 13px;
        font-weight: 500;
        color: var(--text-secondary);
    }

    .hero-sub {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.09em;
        text-transform: uppercase;
        color: var(--text-muted);
        margin-top: 3px;
    }

    .hero-sub span + span::before {
        content: '·';
        margin: 0 7px;
        color: var(--text-muted);
    }

    .hero-actions {
        display: flex;
        align-items: center;
        gap: 8px;
        margin-top: 8px;
    }

    .play-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 5px 14px;
        border-radius: 999px;
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 12px;
        font-weight: 600;
    }

    .play-btn:hover {
        background: var(--accent-color-hover);
    }

    .shuffle-btn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        padding: 5px 12px;
        border-radius: 999px;
        background: var(--bg-elevated);
        color: var(--text-secondary);
        font-size: 12px;
        font-weight: 500;
    }

    .shuffle-btn:hover {
        color: var(--text-primary);
        background: var(--bg-active);
    }

    .detail-tracks {
        flex: 1;
        overflow-y: auto;
        padding: 8px 10px 16px;
    }

    /* A selected album lands as a short cascade; the cap keeps long albums
       from feeling slow. Keyed remount also returns the list to the top. */
    .track-enter {
        animation: album-track-in 180ms var(--ease-out-quart) both;
        animation-delay: calc(50ms + var(--i, 0) * 16ms);
    }

    @keyframes album-track-in {
        from {
            opacity: 0;
            transform: translate3d(0, 4px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .skeleton-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(144px, 1fr));
        gap: 18px 16px;
        padding: 4px 20px 22px;
    }

    .skeleton-card {
        aspect-ratio: 1 / 1;
        border-radius: var(--radius-sm);
        background: var(--bg-hover);
        animation: skeleton-pulse 1.4s ease-in-out infinite;
    }

    .empty-state {
        flex: 1;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 8px;
        padding: 32px;
        text-align: center;
        color: var(--text-muted);
        font-size: 13px;
    }

    .head-right {
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .mobile-search-trigger {
        display: none;
    }

    .mobile-back-bar {
        display: none;
    }

    @media (max-width: 768px) {
        .albums-split {
            display: flex;
            flex-direction: column;
            overflow-x: clip;
            max-width: 100%;
            min-width: 0;
        }

        .albums-split:not(.mobile-detail) .detail-pane {
            display: none;
        }

        .albums-split.mobile-detail .grid-pane {
            display: none;
        }

        .pane-head {
            flex-wrap: wrap;
            align-items: center;
            gap: 8px 10px;
            padding: 16px 16px 12px;
        }

        .pane-head::after {
            left: 16px;
            right: 16px;
        }

        .head-left {
            flex: 1 1 100%;
        }

        .head-right {
            width: 100%;
            justify-content: space-between;
        }

        .mobile-search-trigger {
            margin-left: auto;
        }

        .pane-kicker {
            display: none;
        }

        .pane-title {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
            line-height: 1.05;
        }

        .mobile-search-trigger {
            display: grid;
            place-items: center;
            width: 44px;
            height: 44px;
            border-radius: 50%;
            color: var(--text-primary);
            flex-shrink: 0;
        }

        .grid-scroll {
            padding: 4px 16px 28px;
            overflow-x: clip;
        }

        /* Empty album shelf reads as a start screen, not a centered placeholder. */
        .empty-state {
            justify-content: flex-start;
            align-items: stretch;
            padding: 0 16px;
            text-align: left;
        }

        .skeleton-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
            gap: 12px 10px;
            padding: 4px 16px 24px;
        }

        /* The detail arrives as a sheet, like Now Playing, instead of popping. */
        .albums-split.mobile-detail .detail-pane {
            background: var(--bg-primary);
            animation: dp-sheet-up 220ms var(--ease-out-quart) both;
        }

        .mobile-back-bar {
            display: flex;
            align-items: center;
            padding: 8px 12px 0;
            border-bottom: none;
            flex-shrink: 0;
            background: color-mix(in oklab, var(--ambient) 42%, var(--bg-primary));
        }

        .mobile-back-btn {
            display: inline-flex;
            align-items: center;
            gap: 6px;
            min-height: 44px;
            padding: 0 12px;
            border-radius: 999px;
            font-size: 14px;
            font-weight: 500;
            color: var(--text-primary);
            background: color-mix(in srgb, var(--bg-primary) 45%, transparent);
        }

        .album-hero {
            flex-direction: column;
            align-items: center;
            text-align: center;
            gap: 14px;
            padding: 12px 20px 20px;
            background:
                radial-gradient(
                    110% 80% at 50% 0%,
                    color-mix(in oklab, var(--ambient) 60%, var(--accent-color) 25%),
                    transparent 74%
                ),
                linear-gradient(180deg, color-mix(in oklab, var(--ambient) 42%, var(--bg-primary)) 0%, var(--bg-primary) 100%);
        }

        .album-hero-cover {
            border-radius: var(--cover-radius-lg);
            overflow: hidden;
        }

        /* The sheet's hero keeps a single clean cover; the print stack is a desktop detail. */
        .album-hero-cover::before,
        .album-hero-cover::after {
            display: none;
        }

        .hero-meta {
            width: 100%;
            align-items: center;
            gap: 4px;
        }

        /* Matches the sheet titles the other views use. */
        .hero-meta h2 {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
            line-height: 1.05;
            white-space: normal;
            text-wrap: balance;
        }

        .hero-artist {
            font-size: 14.5px;
            font-weight: 500;
        }

        .hero-sub {
            justify-content: center;
            font-size: 12.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .hero-sub span + span::before {
            content: ', ';
            margin: 0;
        }

        .hero-actions {
            width: 100%;
            max-width: 360px;
            display: grid;
            grid-template-columns: 1fr 1fr;
            gap: 10px;
            margin-top: 12px;
        }

        .play-btn,
        .shuffle-btn {
            min-height: 48px;
            justify-content: center;
            padding: 0 16px;
            font-size: 14px;
        }

        .shuffle-btn {
            background: transparent;
            border: 1px solid var(--border-strong);
            color: var(--text-primary);
        }

        .detail-tracks {
            padding: 6px 10px 24px;
        }

        /* The sheet is the single entrance here; inner slots ride it. */
        .album-hero-cover,
        .hero-meta,
        .track-enter {
            animation: none;
        }
    }
</style>
