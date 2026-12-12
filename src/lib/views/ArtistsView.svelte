<script lang="ts">
    import { createVirtualizer } from '@tanstack/svelte-virtual';
    import { ArrowLeft, Play, Search, Shuffle, UserRound } from 'lucide-svelte';
    import { onDestroy, onMount, untrack } from 'svelte';
    import { SvelteSet } from 'svelte/reactivity';
    import { formatAlbumArtist } from '../api';
    import AlbumCard from '../components/AlbumCard.svelte';
    import BlurredArt from '../components/BlurredArt.svelte';
    import EmptyState from '../components/EmptyState.svelte';
    import TrackRow from '../components/TrackRow.svelte';
    import { mobileViewport } from '../mobile.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Album, Artist, Track } from '../types';

    type ArtistRow =
        | { kind: 'all' }
        | { kind: 'letter'; letter: string }
        | { kind: 'artist'; artist: Artist };
    type TrackRow =
        | { kind: 'head'; label: string; list: Track[] }
        | { kind: 'track'; track: Track; list: Track[]; index: number };

    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
    const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
    const lc = (s: string) => s.toLowerCase();
    // "Todos los artistas" would otherwise mount a tile per album in the whole library.
    const ALBUM_SHELF_LIMIT = 40;

    let selectedAlbumKey = $state<string | null>(null);
    let mobileDetailOpen = $state(Boolean(appStore.selectedArtistName));
    let isMobile = $derived(mobileViewport.current);

    // Android back: artist detail -> browse list, matching the on-screen back button.
    const viewBack = (): boolean => {
        if (!mobileDetailOpen || !isMobile) return false;
        mobileDetailOpen = false;
        selectedAlbumKey = null;
        return true;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => appStore.clearViewBack(viewBack));
    onMount(() => appStore.clearArtistPrefetchFailures());
    let artistListEl = $state<HTMLDivElement | null>(null);
    let detailScrollEl = $state<HTMLDivElement | null>(null);
    let detailTopHeight = $state(0);
    let artistGridHeight = $state(0);
    const failedSrcs = new SvelteSet<string>();
    let syncedArtistName: string | null = null;

    let artists = $derived(appStore.filteredArtists);

    // Flat row model: "Todos los artistas", then a letter row before each group. Virtualized.
    let artistIndex = $derived.by(() => {
        const groups = new Map<string, Artist[]>();
        for (const artist of artists) {
            const ch = (artist.name.trim()[0] ?? '#').toUpperCase();
            const key = /[A-Z]/.test(ch) ? ch : '#';
            const list = groups.get(key);
            if (list) list.push(artist);
            else groups.set(key, [artist]);
        }
        const sorted = Array.from(groups.entries()).sort(([a], [b]) => {
            if (a === '#') return -1;
            if (b === '#') return 1;
            return collator.compare(a, b);
        });
        const rows: ArtistRow[] = [{ kind: 'all' }];
        const letterAt: string[] = [''];
        const letterRow = new Map<string, number>();
        for (const [letter, group] of sorted) {
            letterRow.set(letter, rows.length);
            rows.push({ kind: 'letter', letter });
            letterAt.push(letter);
            for (const artist of group) {
                rows.push({ kind: 'artist', artist });
                letterAt.push(letter);
            }
        }
        return { rows, letterAt, letterRow, letters: sorted.map(([l]) => l) };
    });

    // Backend artist names are case-insensitive (get_artists keeps one casing), so resolve by lc.
    let selectedArtistObj = $derived.by(() => {
        const name = appStore.selectedArtistName;
        return name ? (artists.find((a) => lc(a.name) === lc(name)) ?? null) : null;
    });
    let selectedArtist = $derived(selectedArtistObj?.name ?? null);
    // Track rows start below .detail-top plus the artist grid when "Todos los artistas" shows.
    let trackListMargin = $derived(detailTopHeight + (selectedArtist ? 0 : artistGridHeight));
    // Deezer/Wikipedia portrait; album covers are never used as artist photos.
    let heroImage = $derived(appStore.artistImage(selectedArtist));

    // Main = credited as album artist (or the album has no album artist tag); otherwise featured.
    let albumSplit = $derived.by(() => {
        if (!selectedArtist) return { main: appStore.filteredAlbums, appears: [] as Album[] };
        const target = lc(selectedArtist);
        const main: Album[] = [];
        const appears: Album[] = [];
        for (const a of appStore.filteredAlbums) {
            const inAlbumArtists = a.albumArtists.some((ar) => lc(ar) === target);
            const inArtists = a.artists.some((ar) => lc(ar) === target);
            if (inAlbumArtists || (a.albumArtists.length === 0 && inArtists)) main.push(a);
            else if (inArtists) appears.push(a);
        }
        return { main, appears };
    });

    $effect(() => {
        if (
            selectedAlbumKey &&
            !albumSplit.main.some((a) => a.albumKey === selectedAlbumKey) &&
            !albumSplit.appears.some((a) => a.albumKey === selectedAlbumKey)
        ) {
            selectedAlbumKey = null;
        }
    });

    let visibleTracks = $derived.by<Track[]>(() => {
        // "Todos los artistas" must not sort or build a row for the whole library: the
        // shelves are the browse affordance, and only a picked album expands into tracks.
        if (!selectedArtist) {
            return selectedAlbumKey ? (appStore.tracksByAlbumKey.get(selectedAlbumKey) ?? []) : [];
        }
        const target = lc(selectedArtist);
        const byArtist = (t: Track) =>
            t.artists.some((ar) => lc(ar) === target) ||
            t.albumArtists.some((ar) => lc(ar) === target);

        if (selectedAlbumKey && !appStore.searchQuery.trim()) {
            return (appStore.tracksByAlbumKey.get(selectedAlbumKey) ?? []).filter(byArtist);
        }
        let list = appStore.filteredTracks.filter(byArtist);
        if (selectedAlbumKey) list = list.filter((t) => t.albumKey === selectedAlbumKey);
        return list.sort((a, b) => {
            const albCmp = collator.compare(a.albumTitle, b.albumTitle);
            if (albCmp !== 0) return albCmp;
            if (a.discNumber !== b.discNumber) return a.discNumber - b.discNumber;
            if (a.trackNumber !== b.trackNumber) return a.trackNumber - b.trackNumber;
            return collator.compare(a.title, b.title);
        });
    });

    let trackSplit = $derived.by(() => {
        if (!selectedArtist) return { main: visibleTracks, feat: [] as Track[] };
        const target = lc(selectedArtist);
        const main: Track[] = [];
        const feat: Track[] = [];
        for (const t of visibleTracks) {
            const isMain =
                t.albumArtists.some((ar) => lc(ar) === target) ||
                lc(t.artists[0] ?? '') === target;
            (isMain ? main : feat).push(t);
        }
        return { main, feat };
    });

    let trackRows = $derived.by<TrackRow[]>(() => {
        const { main, feat } = trackSplit;
        const rows: TrackRow[] = [];
        if (main.length > 0) {
            rows.push({ kind: 'head', label: 'Canciones', list: main });
            main.forEach((track, index) => rows.push({ kind: 'track', track, list: main, index }));
        }
        if (feat.length > 0) {
            rows.push({ kind: 'head', label: 'Colaboraciones', list: feat });
            feat.forEach((track, index) => rows.push({ kind: 'track', track, list: feat, index }));
        }
        return rows;
    });

    // The artist's own songs come first; featured-only artists fall back to their features.
    let primaryList = $derived(trackSplit.main.length > 0 ? trackSplit.main : trackSplit.feat);

    const artistRowSize = (row: ArtistRow | undefined, mobile: boolean) =>
        row?.kind === 'letter' ? (mobile ? 44 : 38) : mobile ? 64 : 56;
    const trackRowSize = (row: TrackRow | undefined, mobile: boolean) =>
        row?.kind === 'head' ? 60 : mobile ? 60 : 48;

    const artistVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => artistListEl,
        estimateSize: () => 56,
        overscan: 8,
    });

    const trackVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => detailScrollEl,
        estimateSize: () => 48,
        overscan: 6,
    });

    $effect(() => {
        const rows = artistIndex.rows;
        const el = artistListEl;
        const mobile = isMobile;
        untrack(() => {
            $artistVirtualizer.setOptions({
                count: rows.length,
                getScrollElement: () => el,
                estimateSize: (i) => artistRowSize(rows[i], mobile),
            });
            $artistVirtualizer.measure();
        });
    });

    $effect(() => {
        const rows = trackRows;
        const el = detailScrollEl;
        const mobile = isMobile;
        const margin = trackListMargin;
        untrack(() => {
            $trackVirtualizer.setOptions({
                count: rows.length,
                getScrollElement: () => el,
                estimateSize: (i) => trackRowSize(rows[i], mobile),
                scrollMargin: margin,
            });
            $trackVirtualizer.measure();
        });
    });

    // "Todos los artistas" is a full grid, so virtualize it by rows like the browse list.
    const ARTIST_MIN = 124;
    const ARTIST_MAX = 168;
    const ARTIST_EXTRA = 46; // portrait margin, name and meta line
    let artistGridWidth = $state(0);
    let artistColGap = $derived(isMobile ? 10 : 14);
    let artistRowGap = $derived(isMobile ? 14 : 18);
    let artistColumns = $derived.by(() => {
        if (artistGridWidth <= 0) return 3;
        const min = isMobile ? 96 : ARTIST_MIN;
        return Math.max(1, Math.floor((artistGridWidth + artistColGap) / (min + artistColGap)));
    });
    let artistColumnWidth = $derived(
        artistGridWidth > 0
            ? (artistGridWidth - (artistColumns - 1) * artistColGap) / artistColumns
            : ARTIST_MIN,
    );
    let artistRowHeight = $derived(
        Math.min(artistColumnWidth, ARTIST_MAX) + ARTIST_EXTRA + artistRowGap,
    );
    let artistGridRowCount = $derived(
        selectedArtist ? 0 : Math.ceil(artists.length / artistColumns),
    );

    const artistGridVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => detailScrollEl,
        estimateSize: () => artistRowHeight,
        scrollMargin: 0,
        paddingStart: 8,
        paddingEnd: 24,
        overscan: 4,
    });

    $effect(() => {
        const count = artistGridRowCount;
        const el = detailScrollEl;
        const rh = artistRowHeight;
        const margin = detailTopHeight;
        const padTop = isMobile ? 6 : 8;
        const padEnd = isMobile ? 20 : 24;
        untrack(() => {
            $artistGridVirtualizer.setOptions({
                count,
                getScrollElement: () => el,
                estimateSize: () => rh,
                scrollMargin: margin,
                paddingStart: padTop,
                paddingEnd: padEnd,
            });
            $artistGridVirtualizer.measure();
        });
    });

    let currentLetter = $derived(
        artistIndex.letterAt[$artistVirtualizer.range?.startIndex ?? 0] ?? '',
    );

    function selectArtist(name: string | null, openDetail = true) {
        syncedArtistName = name;
        appStore.selectedArtistName = name;
        selectedAlbumKey = null;
        detailScrollEl?.scrollTo({ top: 0 });
        if (openDetail) mobileDetailOpen = true;
        if (name && appStore.settings.downloadArtistInformation) {
            void appStore.fetchArtistInfo(name);
        }
    }

    // External selection ("Ir al artista" in the player) must also reset scroll and fetch.
    $effect(() => {
        const name = appStore.selectedArtistName;
        if (!name || name === syncedArtistName) return;
        syncedArtistName = name;
        selectedAlbumKey = null;
        detailScrollEl?.scrollTo({ top: 0 });
        if (appStore.settings.downloadArtistInformation) void appStore.fetchArtistInfo(name);
    });

    // Real portraits for the rows in view; fills in as the list scrolls, two at a time.
    $effect(() => {
        const range = $artistVirtualizer.range;
        if (!range) return;
        const names: string[] = [];
        for (let i = range.startIndex; i <= range.endIndex; i++) {
            const row = artistIndex.rows[i];
            if (row?.kind === 'artist') names.push(row.artist.name);
        }
        if (names.length === 0) return;
        // Fast scrolling must not start lookups for rows the viewport already left.
        const timer = setTimeout(() => appStore.prefetchArtistPhotos(names), 250);
        return () => clearTimeout(timer);
    });

    function jumpToLetter(letter: string) {
        const idx = artistIndex.letterRow.get(letter);
        if (idx !== undefined) $artistVirtualizer.scrollToIndex(idx, { align: 'start' });
    }

    function toggleAlbum(album: Album) {
        selectedAlbumKey = selectedAlbumKey === album.albumKey ? null : album.albumKey;
    }

    function playArtist(name: string) {
        const target = lc(name);
        const tracks = appStore.tracks.filter(
            (t) =>
                t.artists.some((ar) => lc(ar) === target) ||
                t.albumArtists.some((ar) => lc(ar) === target),
        );
        if (tracks.length > 0) void appStore.playTracks(tracks, 0);
    }
</script>

{#snippet albumShelf(title: string, note: string, albums: Album[], showArtist: boolean)}
    <section class="shelf">
        <div class="section-head">
            <h2 class="section-title">{title}</h2>
            <span class="section-count tabular-num">{albums.length}</span>
            {#if note}<span class="section-note">{note}</span>{/if}
        </div>
        <div class="shelf-scroll">
            {#each albums.slice(0, ALBUM_SHELF_LIMIT) as album (album.albumKey)}
                <AlbumCard
                    {album}
                    selected={selectedAlbumKey === album.albumKey}
                    subtitle={showArtist ? formatAlbumArtist(album) : album.year > 0 ? String(album.year) : ''}
                    coverRounded="md"
                    coverShadow="sm"
                    onopen={() => toggleAlbum(album)}
                />
            {/each}
            {#if albums.length > ALBUM_SHELF_LIMIT}
                <button
                    class="album-more"
                    onclick={() => appStore.setSection('albums')}
                    title="Ver todos los álbumes"
                >
                    <span class="more-box tabular-num">+{albums.length - ALBUM_SHELF_LIMIT}</span>
                    <span class="album-title">Ver en Álbumes</span>
                </button>
            {/if}
        </div>
    </section>
{/snippet}

{#snippet artistPortrait(artist: Artist, card = false)}
    {@const photo = appStore.artistImage(artist.name)}
    <span class="portrait" class:portrait-card={card}>
        <span class="portrait-initial" aria-hidden="true">
            {(artist.name.trim()[0] ?? '#').toUpperCase()}
        </span>
        {#if photo && !failedSrcs.has(photo)}
            <img
                class="portrait-photo"
                src={photo}
                alt=""
                loading="lazy"
                decoding="async"
                draggable="false"
                onload={(e) => e.currentTarget.classList.add('loaded')}
                onerror={() => {
                    failedSrcs.add(photo);
                }}
            />
        {/if}
    </span>
{/snippet}

{#snippet artistGrid()}
    <div class="artists-grid" bind:offsetHeight={artistGridHeight}>
        <div
            class="virtual-inner"
            bind:clientWidth={artistGridWidth}
            style="height: {$artistGridVirtualizer.getTotalSize()}px;"
        >
            {#each $artistGridVirtualizer.getVirtualItems().filter((r) => r.index < artistGridRowCount) as vrow (vrow.key)}
                {@const rowArtists = artists.slice(
                    vrow.index * artistColumns,
                    vrow.index * artistColumns + artistColumns,
                )}
                <div
                    class="artist-grid-row"
                    style="height: {vrow.size}px; transform: translate3d(0, {vrow.start - detailTopHeight}px, 0); grid-template-columns: repeat({artistColumns}, minmax(0, 1fr)); column-gap: {artistColGap}px;"
                >
                    {#each rowArtists as artist (artist.name)}
                        <button class="artist-card" onclick={() => selectArtist(artist.name)}>
                            {@render artistPortrait(artist, true)}
                            <span class="artist-card-name truncate">{artist.name}</span>
                            <span class="artist-card-meta tabular-num">
                                {plural(artist.albumCount, 'álbum', 'álbumes')},
                                {plural(artist.trackCount, 'canción', 'canciones')}
                            </span>
                        </button>
                    {/each}
                </div>
            {/each}
        </div>
    </div>
{/snippet}

<section class="artists-view" class:mobile-detail={mobileDetailOpen}>
    <!-- Browse: virtualized, letter-grouped list of round portraits -->
    <aside class="browse">
        <header class="browse-head">
            <div class="browse-head-copy">
                <span class="browse-kicker">Tu música <span class="browse-index">02</span></span>
                <div class="browse-title-row">
                    <h1 class="browse-title">Artistas</h1>
                    <span class="browse-count tabular-num">{plural(artists.length, 'artista', 'artistas')}</span>
                </div>
            </div>
            <button
                class="mobile-search-trigger"
                aria-label="Buscar en la biblioteca"
                onclick={() => (appStore.searchOpen = true)}
            >
                <Search size={20} />
            </button>
        </header>

        {#if artistIndex.letters.length > 4}
            <nav class="jump-strip" aria-label="Saltar a una letra">
                {#each artistIndex.letters as letter (letter)}
                    <button
                        class="jump-pill"
                        class:active={currentLetter === letter}
                        aria-label="Ir a la {letter}"
                        onclick={() => jumpToLetter(letter)}
                    >
                        {letter}
                    </button>
                {/each}
            </nav>
        {/if}

        {#if artists.length === 0 && !appStore.libraryBusy}
            <EmptyState
                title="Todavía no hay artistas"
                description="Agrega una carpeta de música para explorar tus artistas."
                onaction={() => appStore.setSection('folders')}
            >
                {#snippet icon()}
                    <UserRound size={34} strokeWidth={1.3} />
                {/snippet}
            </EmptyState>
        {:else}
            <div bind:this={artistListEl} class="browse-scroll">
                <div class="virtual-inner" style="height: {$artistVirtualizer.getTotalSize()}px;">
                    {#each $artistVirtualizer.getVirtualItems().filter((r) => r.index < artistIndex.rows.length) as vrow (vrow.key)}
                        {@const row = artistIndex.rows[vrow.index]}
                        <div
                            class="vrow"
                            style="height: {vrow.size}px; transform: translate3d(0, {vrow.start}px, 0);"
                        >
                            {#if row.kind === 'letter'}
                                <div class="letter-row" aria-hidden="true">{row.letter}</div>
                            {:else if row.kind === 'all'}
                                <button
                                    class="artist-row"
                                    class:selected={selectedArtist === null}
                                    onclick={() => selectArtist(null)}
                                >
                                    <span class="portrait portrait-all"><UserRound size={20} /></span>
                                    <span class="artist-text">
                                        <span class="artist-name truncate">Todos los artistas</span>
                                        <span class="artist-meta tabular-num">
                                            {plural(appStore.artists.length, 'artista', 'artistas')}
                                        </span>
                                    </span>
                                </button>
                            {:else}
                                {@const artist = row.artist}
                                <button
                                    class="artist-row"
                                    class:selected={selectedArtist === artist.name}
                                    onclick={() => selectArtist(artist.name)}
                                    ondblclick={() => {
                                        selectArtist(artist.name);
                                        playArtist(artist.name);
                                    }}
                                >
                                    {@render artistPortrait(artist)}
                                    <span class="artist-text">
                                        <span class="artist-name truncate">{artist.name}</span>
                                        <span class="artist-meta tabular-num">
                                            <span>{plural(artist.albumCount, 'álbum', 'álbumes')}</span>
                                            <span>{plural(artist.trackCount, 'canción', 'canciones')}</span>
                                        </span>
                                    </span>
                                </button>
                            {/if}
                        </div>
                    {/each}
                </div>
            </div>
        {/if}
    </aside>

    <!-- Detail: hero, album shelves, then one virtualized track list in the same scroller -->
    <div bind:this={detailScrollEl} class="detail">
        <div class="detail-top" bind:offsetHeight={detailTopHeight}>
            <header class="hero">
                {#if heroImage}
                    <BlurredArt src={heroImage} class="hero-backdrop" />
                {/if}
                <button
                    class="back-btn"
                    aria-label="Volver a artistas"
                    onclick={() => {
                        mobileDetailOpen = false;
                        selectedAlbumKey = null;
                    }}
                >
                    <ArrowLeft size={20} />
                </button>

                {#key selectedArtist ?? ''}
                <div class="hero-portrait dp-cover-crossfade">
                    {#if heroImage && !failedSrcs.has(heroImage)}
                        <img
                            class="hero-photo"
                            src={heroImage}
                            alt={selectedArtist ?? 'Todos los artistas'}
                            draggable="false"
                            onerror={() => {
                                failedSrcs.add(heroImage);
                            }}
                        />
                    {:else}
                        <span class="hero-initial" aria-hidden="true">
                            {#if selectedArtist}
                                {(selectedArtist.trim()[0] ?? '#').toUpperCase()}
                            {:else}
                                <UserRound size={56} strokeWidth={1.3} />
                            {/if}
                        </span>
                    {/if}
                </div>

                <div class="hero-text">
                    <span class="hero-kicker">{selectedArtist ? 'Artista' : 'Biblioteca'}</span>
                    <h2 class="hero-name">{selectedArtist ?? 'Todos los artistas'}</h2>
                    <div class="hero-meta tabular-num">
                        {#if selectedArtist}
                            <span>{plural(albumSplit.main.length, 'álbum', 'álbumes')}</span>
                            <span>{plural(trackSplit.main.length, 'canción', 'canciones')}</span>
                            {#if trackSplit.feat.length > 0}
                                <span>Colabora en {trackSplit.feat.length}</span>
                            {/if}
                        {:else}
                            <span>{plural(albumSplit.main.length, 'álbum', 'álbumes')}</span>
                            <span
                                >{plural(
                                    appStore.filteredTracks.length,
                                    'canción',
                                    'canciones',
                                )}</span
                            >
                        {/if}
                    </div>
                    {#if primaryList.length > 0}
                        <div class="hero-actions">
                            <button
                                class="btn-play accent-transition"
                                onclick={() => void appStore.playTracks(primaryList, 0)}
                            >
                                <Play size={18} fill="currentColor" />
                                <span>Reproducir</span>
                            </button>
                            <button
                                class="btn-shuffle"
                                onclick={() => appStore.shufflePlay(primaryList)}
                            >
                                <Shuffle size={17} />
                                <span>Aleatorio</span>
                            </button>
                        </div>
                    {/if}
                </div>
                {/key}
            </header>

            {#if selectedArtist && albumSplit.main.length > 0}
                {@render albumShelf('Álbumes', '', albumSplit.main, false)}
            {/if}
            {#if albumSplit.appears.length > 0}
                {@render albumShelf('Aparece en', 'Álbumes de otros artistas', albumSplit.appears, true)}
            {/if}

            {#if selectedAlbumKey}
                <div class="filter-note">
                    <span class="truncate">
                        Mostrando canciones de
                        {albumSplit.main.find((a) => a.albumKey === selectedAlbumKey)?.title ??
                            albumSplit.appears.find((a) => a.albumKey === selectedAlbumKey)?.title ??
                            'este álbum'}
                    </span>
                    <button class="clear-filter" onclick={() => (selectedAlbumKey = null)}>Mostrar todo</button>
                </div>
            {/if}

            {#if selectedArtist && trackRows.length === 0}
                <div class="empty-inline">No se encontraron canciones.</div>
            {/if}
        </div>

        {#if !selectedArtist}
            {@render artistGrid()}
        {/if}

        <div class="virtual-inner track-list" style="height: {$trackVirtualizer.getTotalSize()}px;">
            {#each $trackVirtualizer.getVirtualItems() as vrow (vrow.key)}
                {@const row = trackRows[vrow.index]}
                <!-- virtual items can lag one tick behind trackRows when switching artists -->
                {#if !row}{:else if row.kind === 'head'}
                    <div
                        class="vrow section-head track-head"
                        class:feat-head={row.label === 'Colaboraciones'}
                        style="height: {vrow.size}px; transform: translate3d(0, {vrow.start - trackListMargin}px, 0);"
                    >
                        <h2 class="section-title">{row.label}</h2>
                        <span class="section-count tabular-num">{row.list.length}</span>
                        {#if row.label === 'Colaboraciones' && selectedArtist}
                            <span class="section-note truncate">Participaciones en canciones de otros artistas</span>
                        {/if}
                        {#if row.list !== primaryList}
                            <button
                                class="mini-play"
                                aria-label="Reproducir {row.label.toLowerCase()}"
                                onclick={() => void appStore.playTracks(row.list, 0)}
                            >
                                <Play size={14} fill="currentColor" />
                            </button>
                        {/if}
                    </div>
                {:else}
                    {@const track = row.track}
                    <TrackRow
                        virtualized
                        {track}
                        index={row.index}
                        list={row.list}
                        number={track.trackNumber > 0 ? track.trackNumber : row.index + 1}
                        isCurrent={appStore.playback.currentTrack?.id === track.id}
                        paused={!appStore.playback.isPlaying || appStore.playback.isPaused}
                        cover="mobile"
                        coverSize={36}
                        albumColumn={track.albumTitle}
                        style="height: {vrow.size}px; transform: translate3d(0, {vrow.start - trackListMargin}px, 0);"
                    />
                {/if}
            {/each}
        </div>
    </div>
</section>

<style>
    .artists-view {
        display: grid;
        grid-template-columns: 300px minmax(0, 1fr);
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    /* ---------- Browse ---------- */
    .browse {
        display: flex;
        flex-direction: column;
        min-width: 0;
        height: 100%;
        overflow: hidden;
        background: color-mix(in oklab, var(--bg-side-pane) 72%, transparent);
        border-right: 1px solid var(--border-subtle);
    }

    .browse-head {
        position: relative;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        padding: 16px 18px 11px;
    }

    .browse-head::after {
        content: '';
        position: absolute;
        left: 18px;
        right: 18px;
        bottom: 0;
        height: 1px;
        background: var(--border-subtle);
    }

    .browse-head-copy {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .browse-kicker {
        display: inline-flex;
        align-items: baseline;
        gap: 7px;
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .browse-index,
    .browse-count {
        font-family: var(--font-display);
        font-style: italic;
        letter-spacing: 0;
        text-transform: none;
    }

    .browse-index {
        font-size: 12px;
    }

    .browse-title-row {
        display: flex;
        align-items: baseline;
        gap: 8px;
        min-width: 0;
    }

    .browse-title {
        font-size: 24px;
        font-weight: 700;
        letter-spacing: -0.028em;
        line-height: 1.1;
        color: var(--text-primary);
    }

    .browse-count {
        font-size: 14px;
        color: var(--text-muted);
    }

    .jump-strip {
        display: flex;
        gap: 2px;
        padding: 0 12px 8px;
        overflow-x: auto;
        scrollbar-width: none;
        flex-shrink: 0;
    }

    .jump-pill {
        flex: 0 0 auto;
        min-width: 26px;
        height: 26px;
        border-radius: var(--radius-sm);
        font-size: 12px;
        font-weight: 600;
        color: var(--text-muted);
        display: grid;
        place-items: center;
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .jump-pill:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .jump-pill.active {
        background: var(--accent-soft);
        color: var(--accent-text);
    }

    .browse-scroll {
        flex: 1;
        min-height: 0;
        overflow-y: auto;
        overflow-anchor: none;
        contain: strict;
        padding: 0 8px;
    }

    .virtual-inner {
        position: relative;
        width: 100%;
    }

    .vrow {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        contain: layout style paint;
        will-change: transform;
    }

    .letter-row {
        height: 100%;
        display: flex;
        align-items: flex-end;
        padding: 0 10px 5px;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 22px;
        font-weight: 400;
        letter-spacing: 0.02em;
        color: var(--accent-text);
    }

    .artist-row {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 0 10px;
        border-radius: var(--radius-md);
        text-align: left;
        color: var(--text-primary);
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .artist-row:hover {
        background: var(--bg-hover);
    }

    .artist-row.selected {
        background: var(--accent-soft);
    }

    .artist-row.selected .artist-name {
        color: var(--accent-text);
    }

    .portrait {
        position: relative;
        width: 42px;
        height: 42px;
        flex-shrink: 0;
        border-radius: 999px;
        overflow: hidden;
        display: grid;
        place-items: center;
    }

    .portrait-card {
        width: 100%;
        height: auto;
        aspect-ratio: 1;
        max-width: 168px;
        margin-bottom: 6px;
    }

    /* The remote photo fades in over the cover/initial instead of replacing it. */
    .portrait-photo {
        position: absolute;
        inset: 0;
        opacity: 0;
        transition: opacity 220ms var(--ease-out-quart);
    }

    :global(.portrait-photo.loaded) {
        opacity: 1;
    }

    .portrait :global(.cover-art) {
        width: 100%;
    }

    .portrait img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .portrait-initial,
    .portrait-all {
        background: linear-gradient(
            140deg,
            color-mix(in oklab, var(--ambient) 70%, var(--accent-color) 30%),
            var(--ambient-2)
        );
        color: var(--text-primary);
        font-size: 17px;
        font-weight: 600;
    }

    .portrait .portrait-initial {
        width: 100%;
        height: 100%;
        display: grid;
        place-items: center;
    }

    .artists-grid {
        padding: 0 18px;
    }

    .artist-grid-row {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        display: grid;
        align-items: start;
        contain: layout style;
        will-change: transform;
    }

    .artist-card {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 2px;
        min-width: 0;
        text-align: center;
        color: var(--text-primary);
    }

    .artist-card-name {
        max-width: 100%;
        font-size: 13px;
        font-weight: 600;
    }

    .artist-card-meta {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .artist-text {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .artist-name {
        font-size: 15px;
        font-weight: 600;
    }

    .artist-meta {
        display: flex;
        gap: 10px;
        font-size: 12px;
        color: var(--text-muted);
    }

    /* ---------- Detail ---------- */
    .detail {
        position: relative;
        height: 100%;
        min-width: 0;
        overflow-y: auto;
        overflow-anchor: none;
        padding-bottom: 24px;
        /* The queue drawer shrinks this pane while the window stays wide: size by pane, not viewport. */
        container-type: inline-size;
    }

    .hero {
        position: relative;
        display: flex;
        flex-wrap: wrap;
        align-items: flex-end;
        gap: 28px;
        padding: 40px 32px 28px;
        overflow: hidden;
        background:
            radial-gradient(
                120% 140% at 0% 0%,
                color-mix(in oklab, var(--ambient) 75%, var(--accent-color) 25%),
                transparent 70%
            ),
            linear-gradient(180deg, var(--ambient-2), transparent);
    }

    /* Desktop: browse column and hero reach the window frame; controls float over. */
    @media (min-width: 769px) {
        .browse {
            padding-top: var(--chrome-top);
        }

        .hero {
            padding-top: calc(40px + var(--chrome-top));
        }
    }

    .hero :global(.hero-backdrop) {
        --art-opacity: 0.34;
    }

    .hero > :not(:global(.hero-backdrop)) {
        position: relative;
    }

    .hero-photo {
        width: 100%;
        aspect-ratio: 1;
        border-radius: 999px;
        object-fit: cover;
        display: block;
        box-shadow: var(--picture-shadow-lg);
        background: var(--bg-cover);
    }

    .back-btn {
        display: none;
    }

    .hero-portrait {
        position: relative;
        isolation: isolate;
        width: 200px;
        flex-shrink: 0;
    }

    /* Two printed backing rings, like a portrait plate. */
    .hero-portrait::before,
    .hero-portrait::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: 999px;
        z-index: -1;
        transition: transform 480ms var(--ease-out-quart);
    }

    .hero-portrait::before {
        background: color-mix(in oklab, var(--accent-color) 22%, transparent);
        transform: translate3d(10px, 12px, 0);
    }

    .hero-portrait::after {
        border: 1px solid color-mix(in oklab, var(--text-primary) 15%, transparent);
        transform: translate3d(-8px, 14px, 0);
    }

    @media (prefers-reduced-motion: no-preference) {
        .hero:hover .hero-portrait::before {
            transform: translate3d(13px, 16px, 0);
        }

        .hero:hover .hero-portrait::after {
            transform: translate3d(-11px, 18px, 0);
        }
    }

    .hero-initial {
        width: 100%;
        aspect-ratio: 1;
        border-radius: 999px;
        display: grid;
        place-items: center;
        font-size: 72px;
        font-weight: 700;
        color: var(--text-primary);
        background: linear-gradient(
            140deg,
            color-mix(in oklab, var(--ambient) 60%, var(--accent-color) 40%),
            var(--ambient-2)
        );
        box-shadow: var(--picture-shadow-lg);
    }

    .hero-text {
        display: flex;
        flex-direction: column;
        gap: 12px;
        min-width: 0;
    }

    .hero-kicker {
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .hero-name {
        font-size: 56px;
        line-height: 1.02;
        font-weight: 700;
        letter-spacing: -0.035em;
        color: var(--text-primary);
        overflow-wrap: break-word;
        min-width: 0;
    }

    .hero-meta {
        display: flex;
        flex-wrap: wrap;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.09em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .hero-meta span + span::before {
        content: '·';
        margin: 0 8px;
        color: var(--text-muted);
    }

    /* Each artist swaps in as a short editorial cascade. */
    .hero-text > * {
        animation: artist-rise 400ms var(--ease-out-quart) both;
    }

    .hero-text > :nth-child(1) {
        animation-delay: 30ms;
    }

    .hero-text > :nth-child(2) {
        animation-delay: 70ms;
    }

    .hero-text > :nth-child(3) {
        animation-delay: 110ms;
    }

    .hero-text > :nth-child(4) {
        animation-delay: 150ms;
    }

    @keyframes artist-rise {
        from {
            opacity: 0;
            transform: translate3d(0, 8px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .hero-actions {
        display: flex;
        gap: 10px;
        margin-top: 6px;
    }

    .btn-play,
    .btn-shuffle {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        height: 44px;
        padding: 0 22px;
        border-radius: 999px;
        font-size: 15px;
        font-weight: 600;
        transition:
            transform var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart);
    }

    .btn-play {
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .btn-play:hover {
        background: var(--accent-color-hover);
    }

    .btn-shuffle {
        background: color-mix(in oklab, var(--text-primary) 12%, transparent);
        color: var(--text-primary);
    }

    .btn-shuffle:hover {
        background: color-mix(in oklab, var(--text-primary) 18%, transparent);
    }

    .btn-play:active,
    .btn-shuffle:active {
        transform: scale(0.96);
    }

    .section-head {
        display: flex;
        align-items: baseline;
        gap: 10px;
        padding: 22px 32px 10px;
        min-width: 0;
    }

    .shelf .section-head {
        position: relative;
    }

    .shelf .section-head::after {
        content: '';
        position: absolute;
        left: 32px;
        right: 32px;
        bottom: 0;
        height: 1px;
        background: var(--border-subtle);
    }

    .section-title {
        font-size: 20px;
        font-weight: 700;
        letter-spacing: -0.02em;
        color: var(--text-primary);
    }

    .section-count {
        font-family: var(--font-display);
        font-style: italic;
        font-size: 14px;
        color: var(--text-muted);
    }

    .section-note {
        font-size: 13.5px;
        color: var(--text-muted);
        min-width: 0;
    }

    .shelf-scroll {
        display: grid;
        grid-auto-flow: column;
        grid-auto-columns: 148px;
        gap: 14px;
        overflow-x: auto;
        padding: 2px 32px 8px;
        scrollbar-width: thin;
    }

    .album-more {
        display: flex;
        flex-direction: column;
        gap: 6px;
        padding: 6px;
        border-radius: var(--radius-md);
        justify-content: center;
        text-align: center;
    }

    .album-more:hover {
        background: var(--bg-hover);
        transform: translateY(-2px);
    }

    .more-box {
        aspect-ratio: 1;
        display: grid;
        place-items: center;
        border-radius: var(--radius-md);
        border: 1px dashed var(--border-subtle);
        color: var(--text-muted);
        font-size: 20px;
        font-weight: 600;
    }

    .album-title {
        font-size: var(--type-body);
        font-weight: 600;
        color: var(--text-primary);
        margin-top: 4px;
    }

    .filter-note {
        display: flex;
        align-items: center;
        gap: 12px;
        margin: 14px 32px 0;
        font-size: 13.5px;
        color: var(--text-secondary);
        min-width: 0;
    }

    .clear-filter {
        flex-shrink: 0;
        min-height: 32px;
        padding: 0 12px;
        border-radius: 999px;
        font-size: 13.5px;
        font-weight: 600;
        color: var(--accent-text);
        background: var(--accent-soft);
    }

    .track-list {
        width: auto;
        margin: 0 20px;
    }

    .track-head {
        align-items: center;
        padding: 18px 12px 6px;
    }

    .feat-head {
        border-top: 1px solid var(--border-subtle);
    }

    .mini-play {
        margin-left: auto;
        width: 32px;
        height: 32px;
        border-radius: 999px;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        color: var(--accent-text);
        background: var(--accent-soft);
    }

    .empty-inline {
        padding: 32px;
        text-align: center;
        font-size: 13.5px;
        color: var(--text-muted);
    }

    /* Pane width, not window width — shrinks when the queue drawer opens. */
    @container (max-width: 860px) {
        .hero-name {
            font-size: 44px;
        }

        .hero-portrait {
            width: 150px;
        }
    }

    /* Desktop windows only: phones keep the centered layout from the media query above. */
    @media (min-width: 769px) {
        @container (max-width: 560px) {
            .hero {
                flex-direction: column;
                align-items: flex-start;
                gap: 16px;
                padding: 24px 20px 20px;
            }

            .hero-name {
                font-size: 30px;
            }

            .hero-portrait {
                width: 112px;
            }

            .hero-actions {
                flex-wrap: wrap;
            }

            .section-head,
            .shelf-scroll {
                padding-left: 20px;
                padding-right: 20px;
            }

            .shelf .section-head::after {
                left: 20px;
                right: 20px;
            }

            .shelf-scroll {
                grid-auto-columns: 118px;
            }
        }
    }

    .mobile-search-trigger {
        display: none;
    }

    /* ---------- Mobile master/detail ---------- */
    @media (max-width: 768px) {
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
        .artists-view {
            display: flex;
            flex-direction: column;
            overflow-x: clip;
        }

        .artists-view:not(.mobile-detail) .detail,
        .artists-view.mobile-detail .browse {
            display: none;
        }

        /* The revealed pane enters; back stays instant. */
        .artists-view.mobile-detail .detail {
            animation: dp-view-enter 210ms var(--ease-out-quart) both;
        }

        .browse {
            flex: 1;
            border-right: 0;
            background: transparent;
        }

        .browse-head {
            padding: 16px 16px 10px;
        }

        .browse-head::after {
            left: 16px;
            right: 16px;
        }

        /* The shared empty state mounts without a padded wrapper in this pane. */
        .browse :global(.empty-state) {
            padding-left: 16px;
            padding-right: 16px;
        }

        .browse-kicker {
            display: none;
        }

        .browse-title {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
            line-height: 1.05;
        }

        .jump-strip {
            padding: 0 8px 6px;
        }

        .jump-pill {
            min-width: 44px;
            height: 44px;
            font-size: 15px;
        }

        .browse-scroll {
            padding: 0 6px;
        }

        .artist-row .portrait {
            width: 48px;
            height: 48px;
        }

        .artists-grid {
            padding: 0 14px;
        }

        .detail {
            flex: 1;
            min-height: 0;
        }

        .hero {
            flex-direction: column;
            align-items: center;
            text-align: center;
            gap: 18px;
            padding: 12px 20px 20px;
            background:
                radial-gradient(
                    120% 90% at 50% 0%,
                    color-mix(in oklab, var(--ambient) 65%, var(--accent-color) 35%),
                    transparent 75%
                ),
                linear-gradient(180deg, var(--ambient-2), transparent);
        }

        .back-btn {
            display: grid;
            place-items: center;
            align-self: flex-start;
            width: 44px;
            height: 44px;
            border-radius: 999px;
            color: var(--text-primary);
            background: color-mix(in oklab, var(--bg-primary) 35%, transparent);
        }

        .hero-portrait {
            width: min(56vw, 220px);
        }

        .hero-text {
            align-items: center;
            width: 100%;
        }

        .hero-kicker {
            display: none;
        }

        .hero-name {
            font-family: var(--font-display);
            font-size: 32px;
            font-weight: 500;
            letter-spacing: -0.015em;
        }

        .hero-meta {
            justify-content: center;
            font-size: 13px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .hero-meta span + span::before {
            content: ', ';
            margin: 0;
        }

        .hero-actions {
            width: 100%;
            max-width: 360px;
        }

        .btn-play,
        .btn-shuffle {
            flex: 1;
            justify-content: center;
            height: 48px;
        }

        .section-head {
            padding: 18px 16px 8px;
        }

        .shelf .section-head::after {
            left: 16px;
            right: 16px;
        }

        .shelf-scroll {
            grid-auto-columns: 132px;
            gap: 10px;
            padding: 2px 16px 8px;
        }

        .filter-note {
            margin: 12px 16px 0;
        }

        .clear-filter {
            min-height: 44px;
        }

        .track-list {
            margin: 0 6px;
        }

        .track-head {
            padding: 18px 10px 6px;
        }

        .mini-play {
            width: 44px;
            height: 44px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .hero-text > * {
            animation: none;
        }
    }
</style>
