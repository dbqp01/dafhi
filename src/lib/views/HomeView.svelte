<script lang="ts">
    import {
        AudioLines,
        ChevronLeft,
        ChevronRight,
        Clock,
        Disc3,
        Folder,
        FolderPlus,
        Heart,
        ListMusic,
        MoreVertical,
        Music,
        Pause,
        Play,
        Search,
        Settings,
        Shuffle,
        Sparkles,
    } from 'lucide-svelte';
    import {
        formatCompactTrackArtist,
        formatCompactTrackTitle,
        formatDuration,
        formatTrackArtist,
        resolveArtworkUrl,
    } from '../api';
    import BrandMark from '../components/BrandMark.svelte';
    import CoverArt from '../components/CoverArt.svelte';
    import { prefersReducedMotion } from '../mobile';
    import { mobileViewport } from '../mobile.svelte';
    import PlayingBars from '../components/PlayingBars.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Track } from '../types';

    let isPaused = $derived(!appStore.playback.isPlaying || appStore.playback.isPaused);
    let stats = $derived(appStore.libraryStats);
    // Captured once so View Transition screenshots never freeze mid-stagger at opacity 0.
    const enterAnimates = !appStore.viewTransitionActive;

    let hour = $state(new Date().getHours());
    let dateLabel = $derived.by(() => {
        void hour;
        const label = new Intl.DateTimeFormat('es-ES', {
            weekday: 'long',
            day: 'numeric',
            month: 'long',
        }).format(new Date());
        return label.charAt(0).toUpperCase() + label.slice(1);
    });
    let greeting = $derived(
        hour < 5 ? 'Buenas noches' : hour < 12 ? 'Buenos días' : hour < 18 ? 'Buenas tardes' : 'Buenas noches',
    );

    // Keep the greeting honest across the day boundary while the app stays open.
    $effect(() => {
        const refresh = () => {
            hour = new Date().getHours();
        };
        // Greeting only changes at hour boundaries; visibilitychange covers wakes.
        const id = setInterval(refresh, 5 * 60_000);
        document.addEventListener('visibilitychange', refresh);
        return () => {
            clearInterval(id);
            document.removeEventListener('visibilitychange', refresh);
        };
    });

    // Fallback to recently added tracks if no listening history exists yet
    let recentTracks = $derived.by<Track[]>(() => {
        if (appStore.recentlyPlayed.length > 0) return appStore.recentlyPlayed;
        return [...appStore.tracks]
            .sort((a, b) => (b.dateAdded || 0) - (a.dateAdded || 0))
            .slice(0, 14);
    });

    let hasRecentHistory = $derived(appStore.recentlyPlayed.length > 0);
    let lovedTracks = $derived(appStore.lovedTracks);

    let currentTrack = $derived(appStore.playback.currentTrack);
    let leadTrack = $derived(currentTrack ?? recentTracks[0] ?? null);
    let leadArtUrl = $derived(resolveArtworkUrl(leadTrack?.artworkId ?? null));
    let playProgress = $derived(
        currentTrack && currentTrack.durationMs > 0
            ? Math.min(1, Math.max(0, appStore.playback.positionMs / currentTrack.durationMs))
            : 0,
    );
    let upNextTracks = $derived.by<Track[]>(() => {
        const q = appStore.playback.queue;
        const idx = appStore.playback.queueIndex;
        if (q.length === 0 || idx === null || idx < 0) return [];
        return q.slice(idx + 1, idx + 4);
    });

    // One card per album so a full-album session does not flood a shelf with copies.
    function uniquePerAlbum(list: Track[], excludeAlbum: string | null, limit = 10): Track[] {
        const seen = new Set<string>();
        const out: Track[] = [];
        for (const t of list) {
            if (excludeAlbum && t.albumKey === excludeAlbum) continue;
            const key = t.albumKey || `track:${t.id}`;
            if (seen.has(key)) continue;
            seen.add(key);
            out.push(t);
            if (out.length === limit) break;
        }
        return out;
    }

    let recentShelf = $derived(uniquePerAlbum(recentTracks, leadTrack?.albumKey ?? null));
    let topPlayed = $derived(appStore.mostPlayed.slice(0, 10));
    let leadArtists = $derived(
        leadTrack ? (leadTrack.artists.length > 0 ? leadTrack.artists : leadTrack.albumArtists) : [],
    );

    // Right context rail: top 4 artists + live lyrics / up-next card (breathes cleanly above footer).
    let topArtists = $derived.by(() =>
        [...appStore.artists]
            .sort((a, b) => b.trackCount - a.trackCount)
            .slice(0, 4),
    );

    $effect(() => {
        // The context rail is hidden on phones; don't warm photos nobody sees.
        if (mobileViewport.current || searchTerm || topArtists.length === 0) return;
        const names = topArtists.map((a) => a.name);
        const timer = setTimeout(() => appStore.prefetchArtistPhotos(names), 350);
        return () => clearTimeout(timer);
    });

    // Quantized to 500ms steps so the dashboard lyrics card tracks the song cleanly at ~2 Hz.
    let lyricsPosHalfSec = $derived(Math.floor(appStore.playback.positionMs / 500) * 500);

    let lyricsPreview = $derived.by<{
        lines: { text: string; active: boolean; past: boolean }[];
        synced: boolean;
    }>(() => {
        const lyr = appStore.lyrics;
        if (!lyr) return { lines: [], synced: false };
        if (lyr.isSynced && lyr.lines.length > 0) {
            let activeIdx = 0;
            for (let i = 0; i < lyr.lines.length; i++) {
                if (lyricsPosHalfSec >= lyr.lines[i].timeMs) activeIdx = i;
                else break;
            }
            const start = Math.max(0, Math.min(activeIdx - 1, Math.max(0, lyr.lines.length - 6)));
            const slice = lyr.lines.slice(start, start + 6);
            return {
                synced: true,
                lines: slice.map((line, offset) => {
                    const idx = start + offset;
                    return {
                        text: line.text || '♪',
                        active: idx === activeIdx,
                        past: idx < activeIdx,
                    };
                }),
            };
        }
        const plain = lyr.text
            .split(/\r?\n/)
            .map((l) => l.trim())
            .filter(Boolean)
            .slice(0, 6);
        return {
            synced: false,
            lines: plain.map((text, idx) => ({ text, active: idx === 0, past: false })),
        };
    });

    // Search turns the dashboard into results: artists, albums and songs, each one a way in.
    let searchTerm = $derived(appStore.searchQuery.trim());
    let searchArtists = $derived(appStore.filteredArtists.slice(0, 10));
    let searchAlbums = $derived(appStore.filteredAlbums.slice(0, 8));
    let searchTracks = $derived(appStore.filteredTracks.slice(0, 12));

    function openSearchArtist(name: string) {
        appStore.searchOpen = false;
        appStore.goToArtist(name);
    }

    function openSearchAlbum(albumKey: string) {
        appStore.searchOpen = false;
        appStore.goToAlbum(albumKey);
    }

    function playSearchTrack(index: number) {
        appStore.searchOpen = false;
        void appStore.playTracks(appStore.filteredTracks, index);
    }

    $effect(() => {
        if (!searchTerm) return;
        const names = searchArtists.map((a) => a.name);
        if (names.length === 0) return;
        // Debounced so each keystroke does not restart the prefetch window.
        const timer = setTimeout(() => appStore.prefetchArtistPhotos(names), 250);
        return () => clearTimeout(timer);
    });

    function playFavorites() {
        if (lovedTracks.length === 0) return;
        void appStore.playTracks(lovedTracks, 0);
    }

    function playLead() {
        if (currentTrack) void appStore.togglePlayPause();
        else void appStore.playTracks(recentTracks, 0);
    }

    function scrollRail(e: MouseEvent, dir: -1 | 1) {
        const shelf = (e.currentTarget as HTMLElement).closest('.shelf');
        const rail = shelf?.querySelector<HTMLElement>('.shelf-rail');
        const card = rail?.querySelector<HTMLElement>('.rail-card');
        const gap = rail ? parseFloat(getComputedStyle(rail).columnGap) || 18 : 18;
        const step = card ? (card.offsetWidth + gap) * 2 : 420;
        rail?.scrollBy({ left: dir * step, behavior: prefersReducedMotion() ? 'auto' : 'smooth' });
    }
</script>

{#snippet shelf(title: string, list: Track[], key: string, showCount: boolean, index: string)}
    <section class="home-section shelf">
        <div class="section-head">
            <div class="section-title">
                <span class="section-index tabular-num">{index}</span>
                <h2>{title}</h2>
            </div>
            <div class="rail-nav">
                <button class="rail-btn" aria-label="Desplazar a la izquierda" onclick={(e) => scrollRail(e, -1)}>
                    <ChevronLeft size={16} />
                </button>
                <button class="rail-btn" aria-label="Desplazar a la derecha" onclick={(e) => scrollRail(e, 1)}>
                    <ChevronRight size={16} />
                </button>
            </div>
        </div>

        <div class="shelf-rail" class:stagger-cards={enterAnimates}>
            {#each list as track, i (`${key}-${track.id}-${i}`)}
                {@const isCurrent = currentTrack?.id === track.id}
                <div
                    class="rail-card"
                    class:feature={i === 0}
                    class:current={isCurrent}
                    style="--i:{Math.min(i, 9)};"
                    role="button"
                    tabindex="0"
                    onclick={() => void appStore.playTracks(list, i)}
                    oncontextmenu={(e) => appStore.openTrackContextMenu(e, track, list)}
                    onkeydown={(e) => {
                        if (e.target !== e.currentTarget) return;
                        if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            void appStore.playTracks(list, i);
                        }
                    }}
                >
                    <div class="card-cover">
                        <span class="rail-index tabular-num" aria-hidden="true"
                            >{String(i + 1).padStart(2, '0')}</span
                        >
                        <CoverArt artworkId={track.artworkId} alt={track.albumTitle || track.title} rounded="md" />
                        {#if showCount}
                            <span class="play-count-badge tabular-num">{appStore.trackPlayCount(track)}×</span>
                        {/if}
                        <button
                            class="card-play accent-transition"
                            aria-label={`Reproducir ${track.title || track.fileName}`}
                            onclick={(e) => {
                                e.stopPropagation();
                                void appStore.playTracks(list, i);
                            }}
                        >
                            <Play size={16} fill="currentColor" />
                        </button>
                    </div>
                    <div class="card-title truncate">
                        {#if isCurrent}<PlayingBars paused={isPaused} />{/if}
                        <span class="truncate">{formatCompactTrackTitle(track.title, track.fileName)}</span>
                    </div>
                    <div class="card-sub truncate">{formatCompactTrackArtist(track)}</div>
                </div>
            {/each}
        </div>
    </section>
{/snippet}

<section class="home-view">
    <div class="top-wash" aria-hidden="true"></div>
    <div class="home-inner" class:stagger-enter={enterAnimates}>
        <header class="masthead">
            <div class="masthead-copy">
                <p class="masthead-kicker">Ciacco · biblioteca</p>
                <h1>{greeting}</h1>
                <p class="masthead-date">{dateLabel}</p>
            </div>
            <div class="masthead-side">
                <div class="head-tools">
                    <button class="tool-btn" aria-label="Buscar" onclick={() => (appStore.searchOpen = true)}>
                        <Search size={20} />
                    </button>
                    <button class="tool-btn" aria-label="Ajustes" onclick={() => appStore.setSection('settings')}>
                        <Settings size={20} />
                    </button>
                </div>
                {#if appStore.tracks.length > 0}
                    <div class="masthead-stats tabular-num">
                        <button class="mast-stat" onclick={() => appStore.setSection('tracks')}>
                            <span class="mast-stat-num">{stats.trackCount.toLocaleString()}</span>
                            <span class="mast-stat-label">{stats.trackCount === 1 ? 'canción' : 'canciones'}</span>
                        </button>
                        <button class="mast-stat" onclick={() => appStore.setSection('albums')}>
                            <span class="mast-stat-num">{stats.albumCount.toLocaleString()}</span>
                            <span class="mast-stat-label">{stats.albumCount === 1 ? 'álbum' : 'álbumes'}</span>
                        </button>
                        <button class="mast-stat" onclick={() => appStore.setSection('artists')}>
                            <span class="mast-stat-num">{stats.artistCount.toLocaleString()}</span>
                            <span class="mast-stat-label">{stats.artistCount === 1 ? 'artista' : 'artistas'}</span>
                        </button>
                        <div class="mast-stat mast-stat-static">
                            <span class="mast-stat-num">{stats.totalHours}</span>
                            <span class="mast-stat-label">horas</span>
                        </div>
                    </div>
                {/if}
            </div>
        </header>

        {#if !searchTerm}
            <!-- Mobile only: quick monochrome actions + organized Explorar grid -->
            {#if appStore.tracks.length > 0}
                <div class="mobile-quick-actions">
                    <button
                        class="m-act-primary accent-transition"
                        onclick={() => appStore.shufflePlay(appStore.tracks)}
                    >
                        <Shuffle size={16} />
                        <span>Todo aleatorio</span>
                    </button>
                    <button
                        class="m-act-ghost"
                        disabled={lovedTracks.length === 0}
                        onclick={playFavorites}
                    >
                        <Heart size={16} fill={lovedTracks.length > 0 ? 'currentColor' : 'none'} />
                        <span>Me gusta ({lovedTracks.length})</span>
                    </button>
                </div>
            {/if}

            {#if appStore.tracks.length > 0}
                <div class="mobile-explore">
                    <span class="mobile-explore-label">Explorar</span>
                    <nav class="more-links" aria-label="Más secciones">
                        <button onclick={() => appStore.setSection('tracks')}>
                            <Music size={18} />
                            <span>Canciones</span>
                        </button>
                        <button onclick={() => appStore.setSection('playlists')}>
                            <ListMusic size={18} />
                            <span>Playlists</span>
                        </button>
                        <button onclick={() => appStore.setSection('highlights')}>
                            <Sparkles size={18} />
                            <span>Destacados</span>
                        </button>
                        <button onclick={() => appStore.setSection('folders')}>
                            <Folder size={18} />
                            <span>Carpetas</span>
                        </button>
                    </nav>
                </div>
            {/if}
        {/if}

        {#if searchTerm}
            <div class="search-groups">
                {#if searchArtists.length === 0 && searchAlbums.length === 0 && searchTracks.length === 0}
                    <p class="loved-empty">Sin resultados para «{searchTerm}».</p>
                {:else}
                    {#if searchArtists.length > 0}
                        <section class="home-section">
                            <div class="section-head">
                                <h2>Artistas</h2>
                                <span class="result-count tabular-num">{appStore.filteredArtists.length}</span>
                            </div>
                            <div class="artist-chips">
                                {#each searchArtists as artist (artist.name)}
                                    {@const photo = appStore.artistImage(artist.name)}
                                    <button class="artist-chip" onclick={() => openSearchArtist(artist.name)}>
                                        <span class="artist-avatar">
                                            {#if photo}
                                                <img src={photo} alt="" loading="lazy" />
                                            {:else}
                                                {artist.name.charAt(0).toUpperCase()}
                                            {/if}
                                        </span>
                                        <span class="artist-name truncate">{artist.name}</span>
                                    </button>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if searchAlbums.length > 0}
                        <section class="home-section">
                            <div class="section-head">
                                <h2>Álbumes</h2>
                                <span class="result-count tabular-num">{appStore.filteredAlbums.length}</span>
                            </div>
                            <div class="quick-grid">
                                {#each searchAlbums as album (album.albumKey)}
                                    <button
                                        class="quick-tile"
                                        onclick={(e) => {
                                            // The result's cover rides into the album detail.
                                            const cover = (e.currentTarget as HTMLElement).querySelector(
                                                '.cover-art',
                                            );
                                            appStore.albumFlipOrigin = cover
                                                ? cover.getBoundingClientRect()
                                                : null;
                                            openSearchAlbum(album.albumKey);
                                        }}
                                    >
                                        <CoverArt
                                            artworkId={album.artworkId}
                                            alt={album.title}
                                            size={56}
                                            rounded="sm"
                                        />
                                        <span class="quick-title">{album.title}</span>
                                    </button>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if searchTracks.length > 0}
                        <section class="home-section">
                            <div class="section-head">
                                <h2>Canciones</h2>
                                <span class="result-count tabular-num">{appStore.filteredTracks.length}</span>
                            </div>
                            <div class="loved-list">
                                {#each searchTracks as track, i (`search-${track.id}`)}
                                    <div
                                        class="loved-row"
                                        role="button"
                                        tabindex="0"
                                        onclick={() => playSearchTrack(i)}
                                        oncontextmenu={(e) =>
                                            appStore.openTrackContextMenu(e, track, appStore.filteredTracks)}
                                        onkeydown={(e) => {
                                            if (e.target !== e.currentTarget) return;
                                            if (e.key === 'Enter' || e.key === ' ') {
                                                e.preventDefault();
                                                playSearchTrack(i);
                                            }
                                        }}
                                    >
                                        <span class="loved-idx tabular-num">{i + 1}</span>
                                        <CoverArt artworkId={track.artworkId} size={40} rounded="sm" />
                                        <div class="loved-meta">
                                            <div class="loved-title truncate">
                                                {track.title || track.fileName}
                                            </div>
                                            <div class="loved-sub">
                                                <span class="truncate">{formatTrackArtist(track)}</span>
                                                {#if track.albumTitle}
                                                    <span class="loved-album truncate">{track.albumTitle}</span>
                                                {/if}
                                            </div>
                                        </div>
                                        <span class="loved-dur tabular-num"
                                            >{formatDuration(track.durationMs)}</span
                                        >
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {/if}
            </div>
        {:else if appStore.tracks.length === 0 && !appStore.libraryBusy}
            <div class="empty-home">
                <div class="empty-copy">
                    <Disc3 size={30} strokeWidth={1.3} class="empty-brand" />
                    <h2 class="empty-title">Tu música, tu biblioteca</h2>
                    <p class="empty-lede">
                        Indícale a Ciacco las carpetas donde vive tu música. Lee las etiquetas que
                        ya tienes, arma las portadas y guarda la cola donde la dejaste.
                    </p>
                    <button class="btn-primary accent-transition" onclick={() => appStore.setSection('folders')}>
                        <FolderPlus size={16} />
                        <span>Agregar carpeta de música</span>
                    </button>
                </div>

                <ul class="empty-notes">
                    <li>
                        <Clock size={16} />
                        <span>Escuchado recientemente y lo más escuchado, según lo que escuchas</span>
                    </li>
                    <li>
                        <Disc3 size={16} />
                        <span>Portadas leídas de los archivos, no una imagen genérica</span>
                    </li>
                    <li>
                        <AudioLines size={16} />
                        <span>Letra a tiempo y ecualizador de 10 bandas</span>
                    </li>
                </ul>
            </div>
        {:else}
            <div class="dash-grid">
                <div class="dash-main">
            <!-- Lead: Soundbeats-style full-bleed cinematic artwork banner -->
            <div
                class="lead"
                role="button"
                tabindex="0"
                aria-label={currentTrack ? 'Abrir reproducción actual' : 'Reproducir pista destacada'}
                onclick={() => (currentTrack ? appStore.openNowPlaying() : playLead())}
                onkeydown={(e) => {
                    if (e.target !== e.currentTarget) return;
                    if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault();
                        if (currentTrack) appStore.openNowPlaying();
                        else playLead();
                    }
                }}
            >
                <div class="lead-copy">
                    {#if leadTrack}
                        <p class="lead-overline">
                            {#if currentTrack && !isPaused}<PlayingBars paused={false} />{/if}
                            <span>{currentTrack ? 'En reproducción' : 'Última reproducción'}</span>
                        </p>
                        <h2 class="lead-title">{leadTrack.title || leadTrack.fileName}</h2>
                        <p class="lead-artist truncate">
                            <span class="truncate">
                                {#each leadArtists as name, i (name)}
                                    <button
                                        class="lead-link"
                                        title={`Ir a ${name}`}
                                        onclick={(e) => {
                                            e.stopPropagation();
                                            appStore.goToArtist(name);
                                        }}>{name}</button
                                    >{i < leadArtists.length - 1 ? ', ' : ''}
                                {/each}
                                {#if leadArtists.length === 0}{formatTrackArtist(leadTrack)}{/if}
                            </span>
                            {#if leadTrack.albumTitle}
                                <span class="lead-sep" aria-hidden="true">·</span>
                                <button
                                    class="lead-link lead-album-inline truncate"
                                    title="Ir al álbum"
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        appStore.goToAlbum(leadTrack.albumKey);
                                    }}>{leadTrack.albumTitle}</button
                                >
                            {/if}
                        </p>
                        {#if currentTrack && currentTrack.durationMs > 0}
                            <div class="lead-progress" aria-hidden="true">
                                <span
                                    class="lead-progress-fill"
                                    style="transform: scaleX({playProgress.toFixed(4)})"
                                ></span>
                            </div>
                            <p class="lead-time tabular-num">
                                <span>{formatDuration(appStore.playback.positionMs)}</span>
                                <span>{formatDuration(currentTrack.durationMs)}</span>
                            </p>
                        {/if}
                    {/if}
                    <div class="lead-actions">
                        <button
                            class="btn-ghost"
                            disabled={appStore.tracks.length === 0}
                            onclick={(e) => {
                                e.stopPropagation();
                                appStore.shufflePlay(appStore.tracks);
                            }}
                        >
                            <Shuffle size={15} />
                            <span>Aleatorio</span>
                        </button>
                        {#if lovedTracks.length > 0}
                            <button
                                class="btn-ghost"
                                onclick={(e) => {
                                    e.stopPropagation();
                                    playFavorites();
                                }}
                            >
                                <Heart size={14} fill="currentColor" />
                                <span>{lovedTracks.length}</span>
                            </button>
                        {/if}
                        {#if leadTrack}
                            <button
                                class="lead-love"
                                class:loved={appStore.trackLove(leadTrack) === 1}
                                aria-label={appStore.trackLove(leadTrack) === 1 ? 'Quitar de Me gusta' : 'Me gusta'}
                                onclick={(e) => {
                                    e.stopPropagation();
                                    void appStore.toggleTrackLove(leadTrack);
                                }}
                            >
                                <Heart
                                    size={18}
                                    fill={appStore.trackLove(leadTrack) === 1 ? 'currentColor' : 'none'}
                                />
                            </button>
                            <button
                                class="lead-play-circle accent-transition"
                                aria-label={currentTrack && !isPaused ? 'Pausar' : 'Reproducir'}
                                onclick={(e) => {
                                    e.stopPropagation();
                                    playLead();
                                }}
                            >
                                {#if currentTrack && !isPaused}
                                    <Pause size={18} fill="currentColor" />
                                {:else}
                                    <Play size={18} fill="currentColor" />
                                {/if}
                            </button>
                        {/if}
                    </div>
                </div>
                <div class="lead-art" aria-hidden="true">
                    {#if leadArtUrl}
                        <img
                            class="lead-art-img"
                            src={leadArtUrl}
                            alt=""
                            draggable="false"
                            decoding="async"
                        />
                    {:else}
                        <div class="lead-art-empty"><BrandMark size={48} /></div>
                    {/if}
                </div>
            </div>

            {#if recentShelf.length > 0}
                {@render shelf(hasRecentHistory ? 'Escuchado recientemente' : 'Agregado recientemente', recentShelf, 'recent', false, '01')}
            {/if}

            {#if topPlayed.length > 0}
                <section class="home-section chart-section">
                    <div class="section-head">
                        <div class="section-title">
                            <span class="section-index tabular-num">02</span>
                            <h2>Lo más escuchado</h2>
                        </div>
                        <span class="section-note tabular-num">{topPlayed.length} en el índice</span>
                    </div>
                    <div class="chart-list" class:stagger-cards={enterAnimates}>
                        {#each topPlayed as track, i (`top-${track.id}`)}
                            {@const isCurrent = currentTrack?.id === track.id}
                            <div
                                class="chart-row"
                                class:current={isCurrent}
                                style="--i:{Math.min(i, 9)};"
                                role="button"
                                tabindex="0"
                                onclick={() => void appStore.playTracks(topPlayed, i)}
                                oncontextmenu={(e) => appStore.openTrackContextMenu(e, track, topPlayed)}
                                onkeydown={(e) => {
                                    if (e.target !== e.currentTarget) return;
                                    if (e.key === 'Enter' || e.key === ' ') {
                                        e.preventDefault();
                                        void appStore.playTracks(topPlayed, i);
                                    }
                                }}
                            >
                                <span class="chart-rank tabular-num" class:top={i < 3}>
                                    {String(i + 1).padStart(2, '0')}
                                </span>
                                <CoverArt artworkId={track.artworkId} size={44} rounded="sm" />
                                <div class="loved-meta">
                                    <div class="loved-title truncate">{track.title || track.fileName}</div>
                                    <div class="loved-sub">
                                        <span class="truncate">{formatTrackArtist(track)}</span>
                                    </div>
                                </div>
                                <span class="chart-plays tabular-num">{appStore.trackPlayCount(track)}×</span>
                                <button
                                    class="chart-play"
                                    aria-label={`Reproducir ${track.title || track.fileName}`}
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        void appStore.playTracks(topPlayed, i);
                                    }}
                                >
                                    <Play size={14} fill="currentColor" />
                                </button>
                                <button
                                    class="mobile-more-btn"
                                    aria-label="Opciones de la canción"
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        appStore.openTrackContextMenu(e, track, topPlayed);
                                    }}
                                >
                                    <MoreVertical size={18} />
                                </button>
                            </div>
                        {/each}
                    </div>
                </section>
            {/if}

            <!-- Favorites compact quick-play list -->
            <section class="home-section loved-section">
                <div class="section-head">
                    <div class="section-title">
                        <span class="section-index tabular-num">03</span>
                        <h2>Me gusta</h2>
                    </div>
                    {#if lovedTracks.length > 0}
                        <button class="section-action" onclick={playFavorites}>
                            <Play size={12} fill="currentColor" />
                            <span>Reproducir todo</span>
                        </button>
                    {/if}
                </div>

                {#if lovedTracks.length === 0}
                    <p class="loved-empty">Toca el corazón en cualquier canción para armar tu lista de Me gusta.</p>
                {:else}
                    <div class="loved-list">
                        {#each lovedTracks.slice(0, 12) as track, i (`loved-${track.id}-${i}`)}
                            {@const isCurrent = currentTrack?.id === track.id}
                            <div
                                class="loved-row"
                                class:current={isCurrent}
                                role="button"
                                tabindex="0"
                                onclick={() => void appStore.playTracks(lovedTracks, i)}
                                oncontextmenu={(e) => appStore.openTrackContextMenu(e, track, lovedTracks)}
                                onkeydown={(e) => {
                                    if (e.target !== e.currentTarget) return;
                                    if (e.key === 'Enter' || e.key === ' ') {
                                        e.preventDefault();
                                        void appStore.playTracks(lovedTracks, i);
                                    }
                                }}
                            >
                                <span class="loved-idx tabular-num">
                                    {#if isCurrent}
                                        <PlayingBars paused={isPaused} />
                                    {:else}
                                        {i + 1}
                                    {/if}
                                </span>
                                <CoverArt artworkId={track.artworkId} size={40} rounded="sm" />
                                <div class="loved-meta">
                                    <div class="loved-title truncate">{track.title || track.fileName}</div>
                                    <div class="loved-sub">
                                        <span class="truncate">{formatTrackArtist(track)}</span>
                                        {#if track.albumTitle}
                                            <span class="loved-album truncate">{track.albumTitle}</span>
                                        {/if}
                                    </div>
                                </div>
                                <button
                                    class="loved-heart"
                                    aria-label="Quitar de Me gusta"
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        void appStore.toggleTrackLove(track);
                                    }}
                                >
                                    <Heart size={14} fill="currentColor" />
                                </button>
                                <span class="loved-dur tabular-num">{formatDuration(track.durationMs)}</span>
                                <button
                                    class="mobile-more-btn"
                                    aria-label="Opciones de la canción"
                                    onclick={(e) => {
                                        e.stopPropagation();
                                        appStore.openTrackContextMenu(e, track, lovedTracks);
                                    }}
                                >
                                    <MoreVertical size={18} />
                                </button>
                            </div>
                        {/each}
                    </div>
                {/if}
            </section>
                </div>

                <!-- Right airy context rail (desktop): top artists + live lyrics / up-next -->
                <aside class="dash-aside" aria-label="Resumen rápido">
                    {#if topArtists.length > 0}
                        <section class="aside-block">
                            <div class="aside-head">
                                <h3>Top artistas</h3>
                                <button class="aside-more" onclick={() => appStore.setSection('artists')}>
                                    Ver todos
                                </button>
                            </div>
                            <div class="aside-artists">
                                {#each topArtists as artist, i (artist.name)}
                                    {@const photo = appStore.artistImage(artist.name)}
                                    <button
                                        class="aside-artist-row"
                                        onclick={() => appStore.goToArtist(artist.name)}
                                    >
                                        <span class="aside-artist-index tabular-num"
                                            >{String(i + 1).padStart(2, '0')}</span
                                        >
                                        <span class="aside-artist-avatar">
                                            {#if photo}
                                                <img src={photo} alt="" loading="lazy" decoding="async" />
                                            {:else}
                                                <span>{artist.name.slice(0, 1).toUpperCase()}</span>
                                            {/if}
                                        </span>
                                        <span class="aside-artist-meta">
                                            <span class="aside-artist-name truncate">{artist.name}</span>
                                            <span class="aside-artist-count tabular-num">
                                                {artist.trackCount} {artist.trackCount === 1 ? 'canción' : 'canciones'}
                                            </span>
                                        </span>
                                        <ChevronRight size={14} class="aside-artist-chev" />
                                    </button>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if leadTrack && lyricsPreview.lines.length > 0}
                        <button
                            class="aside-lyrics"
                            aria-label="Abrir letra en reproducción actual"
                            onclick={() => appStore.openNowPlaying('lyrics')}
                        >
                            <div class="aside-lyrics-head">
                                <CoverArt artworkId={leadTrack.artworkId} size={36} rounded="sm" />
                                <div class="aside-lyrics-meta">
                                    <span class="aside-lyrics-title truncate">
                                        {formatCompactTrackTitle(leadTrack.title, leadTrack.fileName)}
                                    </span>
                                    <span class="aside-lyrics-artist truncate">
                                        {formatCompactTrackArtist(leadTrack)}
                                    </span>
                                </div>
                                <AudioLines size={15} class="aside-lyrics-ico" />
                            </div>
                            <div class="aside-lyrics-body">
                                {#each lyricsPreview.lines as line, idx (`lp-${idx}`)}
                                    <p
                                        class="aside-lyric-line"
                                        class:active={line.active}
                                        class:past={line.past}
                                    >
                                        {line.text}
                                    </p>
                                {/each}
                            </div>
                        </button>
                    {:else if upNextTracks.length > 0}
                        <section class="aside-block">
                            <div class="aside-head">
                                <h3>A continuación</h3>
                                <button class="aside-more" onclick={() => (appStore.queueDrawerOpen = true)}>
                                    Ver todo
                                </button>
                            </div>
                            <div class="aside-artists">
                                {#each upNextTracks as nextTrack, offset (`un-${nextTrack.id}-${offset}`)}
                                    <button
                                        class="aside-artist-row"
                                        onclick={() =>
                                            void appStore.playTracks(
                                                appStore.playback.queue,
                                                (appStore.playback.queueIndex ?? 0) + 1 + offset,
                                            )}
                                    >
                                        <CoverArt artworkId={nextTrack.artworkId} size={36} rounded="sm" />
                                        <span class="aside-artist-meta">
                                            <span class="aside-artist-name truncate">
                                                {formatCompactTrackTitle(nextTrack.title, nextTrack.fileName)}
                                            </span>
                                            <span class="aside-artist-count truncate">
                                                {formatCompactTrackArtist(nextTrack)}
                                            </span>
                                        </span>
                                    </button>
                                {/each}
                            </div>
                        </section>
                    {/if}
                </aside>
            </div>
        {/if}
    </div>
</section>

<style>
    .home-view {
        position: relative;
        height: 100%;
        overflow-y: auto;
        background: transparent;
        padding: calc(var(--chrome-top) + 14px) 32px 40px;
    }

    /* Colour wash that scrolls away with the content */
    .top-wash {
        position: absolute;
        inset: 0 0 auto 0;
        height: 460px;
        pointer-events: none;
        background:
            radial-gradient(80% 100% at 0% 0%, color-mix(in oklab, var(--ambient) 70%, transparent), transparent 70%),
            radial-gradient(60% 80% at 100% 0%, color-mix(in oklab, var(--accent-soft) 80%, transparent), transparent 70%);
    }

    :global(:root[data-theme='light']) .top-wash {
        opacity: 0.42;
    }

    .home-inner {
        position: relative;
        max-width: 1360px;
        min-height: 100%;
        margin: 0 auto;
        display: flex;
        flex-direction: column;
        gap: 24px;
    }

    /* 2-column glassy desktop dashboard (Soundbeats-inspired) */
    .dash-grid {
        display: grid;
        grid-template-columns: minmax(0, 1fr) 288px;
        gap: 22px;
        align-items: start;
    }

    .dash-main {
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 28px;
    }

    .dash-aside {
        position: sticky;
        top: 12px;
        display: flex;
        flex-direction: column;
        gap: 22px;
        padding: 4px 0 4px 20px;
        border-left: 1px solid rgba(255, 255, 255, 0.065);
    }

    :global(:root[data-theme='light']) .dash-aside {
        border-left-color: rgba(0, 0, 0, 0.07);
    }

    .aside-block {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .aside-head {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 8px;
    }

    .aside-head h3 {
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.12em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .aside-more {
        font-size: 11.5px;
        font-weight: 500;
        color: var(--text-muted);
        transition: color var(--dur-fast) ease;
    }

    .aside-more:hover {
        color: var(--accent-text);
    }

    .aside-artists {
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .aside-artist-row {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 6px 8px;
        border-radius: var(--radius-md);
        text-align: left;
        transition:
            background-color var(--dur-fast) ease,
            transform 180ms var(--ease-spring);
    }

    .aside-artist-row:hover {
        background: color-mix(in srgb, var(--text-primary) 7%, transparent);
    }

    :global(:root[data-theme='light']) .aside-artist-row:hover {
        background: rgba(255, 255, 255, 0.82);
        box-shadow: 0 2px 8px rgba(15, 23, 42, 0.05);
    }

    .aside-artist-row:active {
        transform: scale(0.98);
    }

    .aside-artist-index {
        width: 20px;
        flex-shrink: 0;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 12.5px;
        color: var(--text-muted);
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .aside-artist-row:hover .aside-artist-index {
        color: var(--accent-text);
    }

    .aside-artist-avatar {
        width: 36px;
        height: 36px;
        border-radius: 10px;
        overflow: hidden;
        flex-shrink: 0;
        display: grid;
        place-items: center;
        background: color-mix(in srgb, var(--accent-color) 18%, var(--bg-elevated));
        color: var(--accent-text);
        font-size: 13px;
        font-weight: 700;
    }

    .aside-artist-avatar img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        transition: transform 280ms var(--ease-out-quart);
    }

    .aside-artist-row:hover .aside-artist-avatar img {
        transform: scale(1.08);
    }

    .aside-artist-meta {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 1px;
    }

    .aside-artist-name {
        font-size: 13px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .aside-artist-count {
        font-size: 11px;
        color: var(--text-muted);
    }

    .aside-artist-row :global(.aside-artist-chev) {
        color: var(--text-muted);
        opacity: 0.6;
        transition: transform 200ms var(--ease-spring), opacity var(--dur-fast) ease;
    }

    .aside-artist-row:hover :global(.aside-artist-chev) {
        opacity: 1;
        transform: translate3d(2px, 0, 0);
    }

    /* Tinted glass live-lyrics card inspired by Soundbeats */
    .aside-lyrics {
        display: flex;
        flex-direction: column;
        gap: 12px;
        padding: 14px;
        border-radius: var(--radius-lg);
        text-align: left;
        background: linear-gradient(
            155deg,
            color-mix(in oklab, var(--accent-color) 28%, var(--bg-elevated)) 0%,
            color-mix(in oklab, var(--ambient-2) 48%, var(--bg-elevated)) 100%
        );
        border: 1px solid color-mix(in srgb, var(--accent-color) 32%, transparent);
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.14);
        transition:
            transform 240ms var(--ease-spring),
            border-color var(--dur-fast) ease;
    }

    .aside-lyrics:hover {
        transform: translate3d(0, -2px, 0);
        border-color: color-mix(in srgb, var(--accent-color) 52%, transparent);
    }

    :global(:root[data-theme='light']) .aside-lyrics {
        background: linear-gradient(
            155deg,
            color-mix(in oklab, var(--accent-color) 13%, #ffffff) 0%,
            rgba(255, 255, 255, 0.92) 100%
        );
        border-color: color-mix(in srgb, var(--accent-color) 22%, rgba(15, 23, 42, 0.08));
        box-shadow:
            inset 0 1px 0 #ffffff,
            0 10px 26px -12px color-mix(in oklab, var(--accent-color) 28%, rgba(15, 23, 42, 0.14));
    }

    .aside-lyrics:active {
        transform: scale(0.985);
    }

    .aside-lyrics-head {
        display: flex;
        align-items: center;
        gap: 10px;
    }

    .aside-lyrics-meta {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 1px;
    }

    .aside-lyrics-title {
        font-size: 12.5px;
        font-weight: 700;
        color: var(--text-primary);
    }

    .aside-lyrics-artist {
        font-size: 11px;
        color: var(--text-secondary);
    }

    .aside-lyrics-head :global(.aside-lyrics-ico) {
        color: var(--accent-text);
        flex-shrink: 0;
    }

    .aside-lyrics-body {
        display: flex;
        flex-direction: column;
        gap: 5px;
        -webkit-mask-image: linear-gradient(180deg, #000 0%, #000 74%, transparent 100%);
        mask-image: linear-gradient(180deg, #000 0%, #000 74%, transparent 100%);
    }

    .aside-lyric-line {
        font-family: var(--font-sans);
        font-size: 13px;
        font-weight: 500;
        line-height: 1.42;
        color: var(--text-primary);
        opacity: 0.48;
        transition: opacity 220ms ease;
    }

    .aside-lyric-line.past {
        opacity: 0.3;
    }

    .aside-lyric-line.active {
        opacity: 1;
    }

    @media (max-width: 1080px) {
        .dash-grid {
            grid-template-columns: minmax(0, 1fr);
        }

        .dash-aside {
            position: static;
        }
    }

    @media (max-width: 768px) {
        .dash-aside {
            display: none;
        }
    }

    /* Smooth staggered GPU entrance on mount (opacity + translate3d only). */
    .home-inner.stagger-enter > * {
        animation: dp-view-enter 300ms var(--ease-out-quart) both;
    }
    .home-inner.stagger-enter > :nth-child(1) { animation-delay: 0ms; }
    .home-inner.stagger-enter > :nth-child(2) { animation-delay: 35ms; }
    .home-inner.stagger-enter > :nth-child(3) { animation-delay: 70ms; }
    .home-inner.stagger-enter > :nth-child(4) { animation-delay: 105ms; }
    .home-inner.stagger-enter > :nth-child(5) { animation-delay: 140ms; }
    .home-inner.stagger-enter > :nth-child(n + 6) { animation-delay: 175ms; }

    /* Editorial entrance: hero lines settle after the card, shelf cards follow in order. */
    @keyframes editorial-rise {
        from {
            opacity: 0;
            transform: translate3d(0, 16px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    @keyframes editorial-art {
        from {
            opacity: 0;
            transform: translate3d(26px, 18px, 0) scale(0.94);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    @keyframes editorial-rule {
        from {
            transform: scaleX(0);
        }
        to {
            transform: scaleX(1);
        }
    }

    .home-inner.stagger-enter .lead-copy > * {
        animation: editorial-rise 520ms var(--ease-out-quart) both;
    }
    .home-inner.stagger-enter .lead-copy > :nth-child(1) { animation-delay: 70ms; }
    .home-inner.stagger-enter .lead-copy > :nth-child(2) { animation-delay: 110ms; }
    .home-inner.stagger-enter .lead-copy > :nth-child(3) { animation-delay: 150ms; }
    .home-inner.stagger-enter .lead-copy > :nth-child(4) { animation-delay: 190ms; }
    .home-inner.stagger-enter .lead-copy > :nth-child(n + 5) { animation-delay: 220ms; }

    .home-inner.stagger-enter .lead-art {
        animation: editorial-art 720ms var(--ease-out-quart) 110ms both;
    }

    .home-inner.stagger-enter .section-head::after {
        animation: editorial-rule 700ms var(--ease-out-quart) 150ms both;
    }

    .home-inner.stagger-enter .rail-card {
        animation: editorial-rise 440ms var(--ease-out-quart) both;
        animation-delay: calc(160ms + var(--i, 0) * 30ms);
    }

    .home-inner.stagger-enter .chart-row {
        animation: editorial-rise 400ms var(--ease-out-quart) both;
        animation-delay: calc(120ms + var(--i, 0) * 28ms);
    }

    h1,
    h2 {
        text-wrap: balance;
        overflow-wrap: break-word;
        min-width: 0;
    }

    /* Masthead: editorial greeting, date and a hairline-separated library index */
    .masthead {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 20px 32px;
        padding-bottom: 18px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .masthead-copy {
        display: flex;
        flex-direction: column;
        gap: 6px;
        min-width: 0;
    }

    .masthead-kicker {
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    h1 {
        font-family: var(--font-sans);
        font-size: clamp(32px, 3.8vw, 46px);
        font-weight: 700;
        letter-spacing: -0.035em;
        line-height: 1.04;
    }

    .masthead-date {
        font-size: 11.5px;
        font-weight: 500;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .masthead-side {
        display: flex;
        align-items: flex-end;
        gap: 16px;
        flex-shrink: 0;
    }

    .masthead-stats {
        display: flex;
        align-items: stretch;
    }

    .mast-stat {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 2px;
        padding: 0 18px;
        border-left: 1px solid var(--border-subtle);
        border-radius: 0;
        text-align: left;
        color: inherit;
        transition: opacity var(--dur-fast) ease;
    }

    .mast-stat:first-child {
        padding-left: 0;
        border-left: 0;
    }

    .mast-stat-num {
        font-family: var(--font-display);
        font-size: 27px;
        line-height: 1;
        letter-spacing: -0.02em;
        color: var(--text-primary);
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .mast-stat-label {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    button.mast-stat:hover .mast-stat-num {
        color: var(--accent-text);
    }

    button.mast-stat:active {
        transform: translate3d(0, 1px, 0);
    }

    .mast-stat-static .mast-stat-num {
        color: var(--text-secondary);
    }

    .head-tools {
        display: none;
        gap: 6px;
    }

    .tool-btn {
        width: 44px;
        height: 44px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-primary);
        background: color-mix(in oklab, var(--bg-elevated) 54%, transparent);
        border: 1px solid color-mix(in srgb, var(--text-primary) 9%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .tool-btn :global(svg) {
        transition: transform 220ms var(--ease-spring);
    }

    @media (hover: hover) {
        .tool-btn:hover {
            background: color-mix(in oklab, var(--bg-elevated) 76%, transparent);
            border-color: var(--border-strong);
        }

        .tool-btn:hover :global(svg) {
            transform: scale(1.1);
        }
    }

    .tool-btn:active {
        transform: scale(0.92);
    }

    .mobile-quick-actions,
    .mobile-explore {
        display: none;
    }

    @media (max-width: 768px) {
        .mobile-quick-actions {
            display: grid;
            grid-template-columns: 1fr 1fr;
            gap: 10px;
        }

        .m-act-primary,
        .m-act-ghost {
            height: 48px;
            border-radius: 999px;
            display: inline-flex;
            align-items: center;
            justify-content: center;
            gap: 8px;
            font-size: 13.5px;
            font-weight: 600;
            transition: transform var(--dur-fast) var(--ease-spring), background-color var(--dur-fast) ease;
        }

        .m-act-primary {
            background: var(--accent-color);
            color: var(--color-on-accent);
        }

        .m-act-ghost {
            background: color-mix(in oklab, var(--bg-elevated) 56%, transparent);
            border: 1px solid color-mix(in srgb, var(--text-primary) 12%, transparent);
            box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
            color: var(--text-primary);
        }

        .m-act-primary:active:not(:disabled),
        .m-act-ghost:active:not(:disabled) {
            transform: scale(0.95);
        }

        .mobile-explore {
            display: flex;
            flex-direction: column;
            gap: 10px;
            order: 9;
        }

        .mobile-explore-label {
            font-size: 13px;
            font-weight: 600;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .more-links {
            display: grid;
            grid-template-columns: repeat(2, minmax(0, 1fr));
            gap: 8px;
        }

        .more-links button {
            height: 56px;
            padding: 0 14px;
            border-radius: 12px;
            display: flex;
            flex-direction: row;
            align-items: center;
            justify-content: flex-start;
            gap: 10px;
            font-size: 13.5px;
            font-weight: 500;
            color: var(--text-secondary);
            background: transparent;
            border: 1px solid var(--border-subtle);
            transition: background-color var(--dur-fast) ease;
        }

        .more-links button :global(svg) {
            flex-shrink: 0;
            color: var(--text-muted);
        }

        .more-links button:active {
            background: var(--bg-active);
            color: var(--text-primary);
        }

        .mobile-quick-actions .m-act-primary,
        .mobile-quick-actions .m-act-ghost {
            border-radius: 12px;
        }
    }

    /* Lead: editorial split cover — large serif title on the left, a stacked print on the right */
    .lead {
        position: relative;
        isolation: isolate;
        overflow: hidden;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: clamp(18px, 3vw, 44px);
        min-height: 292px;
        padding: clamp(20px, 2.6vw, 38px);
        border-radius: clamp(18px, 2.2vw, 28px);
        cursor: pointer;
        background:
            radial-gradient(90% 130% at 0% 0%, color-mix(in oklab, var(--ambient) 72%, transparent), transparent 62%),
            radial-gradient(70% 110% at 100% 100%, color-mix(in oklab, var(--accent-soft) 70%, transparent), transparent 60%),
            color-mix(in oklab, var(--bg-elevated) 52%, transparent);
        border: 1px solid var(--border-strong);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
    }

    :global(:root[data-theme='light']) .lead {
        background:
            radial-gradient(90% 130% at 0% 0%, color-mix(in oklab, var(--ambient) 90%, transparent), transparent 62%),
            radial-gradient(70% 110% at 100% 100%, color-mix(in oklab, var(--accent-soft) 55%, transparent), transparent 60%),
            #ffffff;
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.8);
    }

    .lead-copy {
        position: relative;
        z-index: 1;
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .lead-overline {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .lead-title {
        font-family: var(--font-sans);
        font-size: clamp(30px, 3.8vw, 48px);
        font-weight: 700;
        letter-spacing: -0.04em;
        line-height: 1.05;
        color: var(--text-primary);
        display: -webkit-box;
        -webkit-line-clamp: 3;
        line-clamp: 3;
        -webkit-box-orient: vertical;
        overflow: hidden;
        text-wrap: balance;
    }

    .lead-artist {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: 15.5px;
        color: var(--text-secondary);
    }

    .lead-sep {
        opacity: 0.5;
        margin: 0 4px;
    }

    .lead-album-inline {
        opacity: 0.72;
    }

    .lead-progress {
        position: relative;
        width: min(340px, 100%);
        height: 2px;
        margin-top: 10px;
        border-radius: 999px;
        background: var(--border-strong);
        overflow: hidden;
    }

    .lead-progress-fill {
        display: block;
        width: 100%;
        height: 100%;
        background: var(--accent-color);
        transform-origin: left center;
        transition: transform 400ms linear;
        will-change: transform;
    }

    .lead-time {
        display: flex;
        justify-content: space-between;
        width: min(340px, 100%);
        margin-top: -3px;
        font-family: var(--font-mono);
        font-size: 10px;
        letter-spacing: 0.03em;
        color: var(--text-muted);
    }

    .lead-art {
        position: relative;
        z-index: 1;
        isolation: isolate;
        flex: 0 0 clamp(176px, 19vw, 250px);
        aspect-ratio: 1;
    }

    .lead-art::before,
    .lead-art::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: var(--cover-radius-lg);
        z-index: -1;
        transition: transform 520ms var(--ease-out-quart);
    }

    .lead-art::before {
        background: color-mix(in oklab, var(--accent-color) 26%, transparent);
        transform: translate3d(14px, 14px, 0) rotate(2.2deg);
    }

    .lead-art::after {
        border: 1px solid color-mix(in oklab, var(--text-primary) 14%, transparent);
        transform: translate3d(-9px, 17px, 0) rotate(-2deg);
    }

    .lead-art-img {
        position: relative;
        z-index: 1;
        width: 100%;
        height: 100%;
        object-fit: cover;
        border-radius: var(--cover-radius-lg);
        box-shadow: var(--picture-shadow-lg);
        transition: transform 600ms var(--ease-out-quart);
    }

    .lead-art-empty {
        position: relative;
        z-index: 1;
        display: grid;
        place-items: center;
        width: 100%;
        height: 100%;
        border-radius: var(--cover-radius-lg);
        background: var(--bg-active);
        color: var(--text-muted);
    }

    @media (hover: hover) {
        .lead:hover .lead-art-img {
            transform: scale(1.025) rotate(-0.4deg);
        }

        .lead:hover .lead-art::before {
            transform: translate3d(20px, 20px, 0) rotate(3deg);
        }

        .lead:hover .lead-art::after {
            transform: translate3d(-13px, 23px, 0) rotate(-2.8deg);
        }
    }

    .lead:active .lead-art-img {
        transform: scale(0.99);
    }

    .lead-play-circle {
        width: 48px;
        height: 48px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        background: var(--accent-color);
        color: var(--color-on-accent);
        box-shadow: 0 10px 26px -10px color-mix(in oklab, var(--accent-color) 70%, transparent);
        transition:
            transform 220ms var(--ease-spring),
            background-color var(--dur-fast) var(--ease-out-quart);
    }

    .lead-play-circle:hover {
        background: var(--accent-color-hover);
        transform: scale(1.07);
    }

    .lead-play-circle:active {
        transform: scale(0.93);
    }

    .lead-link {
        font: inherit;
        color: inherit;
        padding: 0;
        max-width: 100%;
        text-align: inherit;
    }

    .lead-link:hover {
        color: var(--accent-text);
        text-decoration: underline;
        text-underline-offset: 3px;
    }

    .lead-actions .btn-ghost {
        min-height: 40px;
        padding: 0 16px;
        font-size: 14px;
    }

    .lead-love {
        width: 40px;
        height: 40px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        color: var(--text-secondary);
        border: 1px solid color-mix(in srgb, var(--text-primary) 13%, transparent);
        background: color-mix(in oklab, var(--bg-primary) 32%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .lead-love :global(svg) {
        transition: transform 240ms var(--ease-spring);
    }

    @media (hover: hover) {
        .lead-love:hover {
            color: var(--color-love);
            border-color: color-mix(in oklab, var(--color-love) 45%, transparent);
            background: color-mix(in oklab, var(--color-love) 10%, transparent);
        }

        .lead-love:hover :global(svg) {
            transform: scale(1.16);
        }
    }

    .lead-love:active {
        transform: scale(0.92);
    }

    .lead-love.loved {
        color: var(--color-love);
        border-color: color-mix(in oklab, var(--color-love) 45%, transparent);
    }

    .lead-actions {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 10px;
        margin-top: 18px;
    }

    .btn-primary,
    .btn-ghost {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        min-height: 44px;
        padding: 0 22px;
        border-radius: 999px;
        font-size: 15px;
        font-weight: 600;
        white-space: nowrap;
        transition:
            transform 220ms var(--ease-spring),
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .btn-primary :global(svg),
    .btn-ghost :global(svg) {
        transition: transform 240ms var(--ease-spring);
    }

    .btn-primary {
        background: var(--accent-color);
        color: var(--color-on-accent);
        padding: 0 28px;
    }

    @media (hover: hover) {
        .btn-primary:hover:not(:disabled) {
            background: var(--accent-color-hover);
            transform: translate3d(0, -1px, 0) scale(1.03);
        }

        .btn-primary:hover:not(:disabled) :global(svg) {
            transform: translate3d(2px, 0, 0) scale(1.08);
        }
    }

    .btn-ghost {
        background: color-mix(in oklab, var(--bg-primary) 30%, transparent);
        border: 1px solid color-mix(in srgb, var(--text-primary) 13%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
        color: var(--text-primary);
        font-weight: 500;
    }

    @media (hover: hover) {
        .btn-ghost:hover:not(:disabled) {
            background: color-mix(in oklab, var(--bg-elevated) 62%, transparent);
            border-color: var(--accent-ring);
            color: var(--accent-text);
            transform: translate3d(0, -1px, 0);
        }

        .btn-ghost:hover:not(:disabled) :global(svg) {
            transform: scale(1.12);
        }
    }

    .btn-primary:active:not(:disabled) {
        transform: scale(0.94);
    }

    .btn-ghost:active:not(:disabled) {
        transform: scale(0.96);
    }

    /* Quick picks */
    .quick-grid {
        display: grid;
        grid-template-columns: repeat(4, minmax(0, 1fr));
        gap: 10px;
        margin-top: -12px;
    }

    .quick-tile {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
        padding: 0 12px 0 0;
        border-radius: var(--radius-md);
        overflow: hidden;
        text-align: left;
        background: color-mix(in oklab, var(--bg-elevated) 54%, transparent);
        border: 1px solid color-mix(in srgb, var(--text-primary) 8%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 9%, transparent);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            transform 240ms var(--ease-out-quart);
    }

    :global(:root[data-theme='light']) .quick-tile {
        background: color-mix(in oklab, var(--bg-elevated) 82%, transparent);
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.72);
    }

    .quick-tile :global(.cover-art) {
        flex-shrink: 0;
        border-radius: 0;
    }

    .quick-tile :global(.cover-art img),
    .quick-tile :global(.cover-art .placeholder) {
        transition: transform 280ms var(--ease-out-quart), opacity 200ms var(--ease-out-quart);
    }

    @media (hover: hover) {
        .quick-tile:hover {
            background: color-mix(in oklab, var(--bg-elevated) 78%, transparent);
            border-color: color-mix(in oklab, var(--accent-color) 24%, var(--border-strong));
            transform: translate3d(0, -2px, 0);
        }

        .quick-tile:hover :global(.cover-art img),
        .quick-tile:hover :global(.cover-art .placeholder) {
            transform: scale(1.05);
        }
    }

    .quick-tile:active {
        transform: scale(0.975);
    }

    .quick-title {
        flex: 1;
        min-width: 0;
        font-size: 13.5px;
        font-weight: 600;
        line-height: 1.25;
        color: var(--text-primary);
        display: -webkit-box;
        -webkit-line-clamp: 2;
        line-clamp: 2;
        -webkit-box-orient: vertical;
        overflow: hidden;
    }

    /* Search results: the dashboard turns into a way to reach what was typed */
    .search-groups {
        display: flex;
        flex-direction: column;
        gap: 28px;
    }

    .result-count {
        font-size: 12.5px;
        color: var(--text-muted);
    }

    .artist-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }

    .artist-chip {
        display: flex;
        align-items: center;
        gap: 10px;
        max-width: 240px;
        height: 56px;
        padding: 0 16px 0 6px;
        border-radius: 999px;
        border: 1px solid color-mix(in srgb, var(--text-primary) 9%, transparent);
        background: color-mix(in oklab, var(--bg-elevated) 50%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            transform 240ms var(--ease-out-quart);
    }

    :global(:root[data-theme='light']) .artist-chip {
        background: color-mix(in oklab, var(--bg-elevated) 82%, transparent);
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.72);
    }

    @media (hover: hover) {
        .artist-chip:hover {
            background: color-mix(in oklab, var(--bg-elevated) 76%, transparent);
            border-color: color-mix(in oklab, var(--accent-color) 26%, var(--border-strong));
            transform: translate3d(0, -2px, 0);
        }

        .artist-chip:hover .artist-avatar img {
            transform: scale(1.07);
        }
    }

    .artist-chip:active {
        transform: scale(0.96);
    }

    .artist-avatar {
        width: 44px;
        height: 44px;
        border-radius: 50%;
        overflow: hidden;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        background: var(--bg-active);
        color: var(--text-secondary);
        font-size: 16px;
        font-weight: 600;
    }

    .artist-avatar img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        transition: transform 280ms var(--ease-out-quart);
    }

    .artist-name {
        font-size: 14px;
        font-weight: 600;
    }

    /* Sections and shelves */
    .home-section {
        display: flex;
        flex-direction: column;
        gap: 12px;
        min-width: 0;
    }

    .section-head {
        position: relative;
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 12px;
        padding-bottom: 10px;
    }

    .section-head::after {
        content: '';
        position: absolute;
        left: 0;
        right: 0;
        bottom: 0;
        height: 1px;
        background: var(--border-subtle);
        transform-origin: left center;
    }

    .section-title {
        display: flex;
        align-items: baseline;
        gap: 10px;
        min-width: 0;
    }

    .section-index {
        flex-shrink: 0;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 14px;
        color: var(--accent-text);
    }

    .section-note {
        flex-shrink: 0;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    h2 {
        font-family: var(--font-sans);
        font-size: 19px;
        font-weight: 700;
        letter-spacing: -0.02em;
    }

    .section-action {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 32px;
        padding: 0 14px;
        border-radius: 999px;
        background: color-mix(in oklab, var(--accent-soft) 90%, transparent);
        border: 1px solid color-mix(in oklab, var(--accent-color) 24%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 8%, transparent);
        color: var(--accent-text);
        font-size: 13.5px;
        font-weight: 500;
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .section-action :global(svg) {
        transition: transform 220ms var(--ease-spring);
    }

    @media (hover: hover) {
        .section-action:hover {
            background: var(--accent-color-muted);
            border-color: color-mix(in oklab, var(--accent-color) 40%, transparent);
        }

        .section-action:hover :global(svg) {
            transform: translate3d(2px, 0, 0) scale(1.1);
        }
    }

    .section-action:active {
        transform: scale(0.95);
    }

    .rail-nav {
        display: flex;
        gap: 6px;
    }

    @media (hover: hover) and (pointer: fine) {
        .rail-nav {
            opacity: 0;
            transition: opacity var(--dur-fast) var(--ease-out-quart);
        }

        .shelf:hover .rail-nav,
        .shelf:focus-within .rail-nav {
            opacity: 1;
        }
    }

    .rail-btn {
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: color-mix(in oklab, var(--bg-elevated) 62%, transparent);
        border: 1px solid color-mix(in srgb, var(--text-primary) 8%, transparent);
        box-shadow: inset 0 1px 0 color-mix(in srgb, var(--text-primary) 7%, transparent);
        color: var(--text-secondary);
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-spring);
    }

    .rail-btn :global(svg) {
        transition: transform 200ms var(--ease-spring);
    }

    @media (hover: hover) {
        .rail-btn:hover {
            color: var(--text-primary);
            background: color-mix(in oklab, var(--bg-elevated) 88%, transparent);
            border-color: var(--border-strong);
        }

        .rail-btn:first-child:hover :global(svg) {
            transform: translate3d(-1.5px, 0, 0);
        }

        .rail-btn:last-child:hover :global(svg) {
            transform: translate3d(1.5px, 0, 0);
        }
    }

    .rail-btn:active {
        transform: scale(0.92);
    }

    .shelf-rail {
        display: flex;
        gap: 18px;
        overflow-x: auto;
        padding: 2px 2px 10px;
        scroll-padding-inline: 2px;
        scrollbar-width: none;
    }

    .shelf-rail::-webkit-scrollbar {
        display: none;
    }

    .rail-card {
        flex: 0 0 168px;
        width: 168px;
        display: flex;
        flex-direction: column;
        gap: 3px;
        cursor: pointer;
        scroll-snap-align: start;
    }

    .rail-card.feature {
        flex-basis: 272px;
        width: 272px;
    }

    .rail-card.feature .card-title {
        font-size: 18px;
    }

    .rail-card.feature .card-sub {
        font-size: 14px;
    }

    .rail-index {
        position: absolute;
        top: 8px;
        left: 8px;
        z-index: 2;
        padding: 2px 7px 3px;
        border-radius: 6px;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 11px;
        line-height: 1;
        letter-spacing: 0.02em;
        color: rgba(255, 255, 255, 0.86);
        background: color-mix(in srgb, #000 34%, transparent);
        backdrop-filter: blur(6px);
        -webkit-backdrop-filter: blur(6px);
        pointer-events: none;
    }

    .rail-card.feature .rail-index {
        top: 12px;
        left: 12px;
        font-size: 13px;
        padding: 3px 9px 4px;
    }

    .card-cover {
        position: relative;
        width: 100%;
        margin-bottom: 6px;
        border-radius: var(--cover-radius-md);
        transition: transform 240ms var(--ease-out-quart);
    }

    /* Crisp static specular top edge highlight on album covers */
    .card-cover::before {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: inherit;
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.13);
        pointer-events: none;
        z-index: 1;
    }

    :global(:root[data-theme='light']) .card-cover::before {
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.35);
    }

    @media (hover: hover) {
        .rail-card:hover .card-cover {
            transform: translate3d(0, -3px, 0) scale(1.015);
        }
    }

    .rail-card:active .card-cover {
        transform: translate3d(0, -1px, 0) scale(0.98);
    }

    /* Ring as a fading overlay so the highlight arrives and leaves, never snaps. */
    .rail-card.current .card-cover::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: inherit;
        box-shadow: inset 0 0 0 2px var(--accent-color);
        opacity: 0;
        pointer-events: none;
        transition: opacity var(--dur-fast) var(--ease-out-quart);
    }

    .rail-card.current .card-cover::after {
        opacity: 1;
    }

    .play-count-badge {
        position: absolute;
        left: 8px;
        top: 8px;
        padding: 2px 8px;
        border-radius: 4px;
        font-size: 12px;
        font-weight: 600;
        background: color-mix(in oklab, var(--bg-primary) 80%, transparent);
        color: var(--text-primary);
    }

    .card-play {
        position: absolute;
        right: 10px;
        bottom: 10px;
        width: 44px;
        height: 44px;
        border-radius: 50%;
        background: var(--accent-color);
        color: var(--color-on-accent);
        display: grid;
        place-items: center;
        box-shadow: var(--shadow-md);
        opacity: 0;
        transform: translate3d(0, 6px, 0) scale(0.88);
        transition:
            opacity 160ms var(--ease-out-quart),
            transform 240ms var(--ease-spring),
            background-color var(--dur-fast) var(--ease-out-quart);
    }

    .rail-card:hover .card-play,
    .rail-card:focus-visible .card-play,
    .card-play:focus-visible {
        opacity: 1;
        transform: translate3d(0, 0, 0) scale(1);
    }

    .card-play:hover {
        background: var(--accent-color-hover);
        transform: scale(1.06);
    }

    .card-play:active {
        transform: scale(0.92);
    }

    .card-title {
        display: flex;
        align-items: center;
        gap: 6px;
        font-size: 15px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .rail-card.current .card-title {
        color: var(--accent-text);
    }

    .card-sub {
        font-size: 13.5px;
        color: var(--text-secondary);
    }

    /* Chart: a numbered editorial index rather than a card grid */
    .chart-list {
        display: flex;
        flex-direction: column;
    }

    .chart-row {
        display: flex;
        align-items: center;
        gap: 14px;
        min-width: 0;
        padding: 9px 6px;
        border-radius: 0;
        border-top: 1px solid var(--border-subtle);
        cursor: pointer;
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .chart-row:last-child {
        border-bottom: 1px solid var(--border-subtle);
    }

    .chart-row:hover {
        background: color-mix(in srgb, var(--text-primary) 4%, transparent);
    }

    .chart-row.current {
        background: var(--accent-soft);
    }

    .chart-rank {
        width: 34px;
        flex-shrink: 0;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 20px;
        line-height: 1;
        text-align: right;
        color: var(--text-muted);
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .chart-rank.top {
        color: var(--accent-text);
    }

    .chart-row:hover .chart-rank {
        color: var(--text-primary);
    }

    .chart-plays {
        flex-shrink: 0;
        min-width: 38px;
        text-align: right;
        font-size: 12px;
        color: var(--text-muted);
    }

    .chart-play {
        width: 32px;
        height: 32px;
        flex-shrink: 0;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-muted);
        opacity: 0;
        transform: translate3d(-4px, 0, 0);
        transition:
            opacity var(--dur-fast) var(--ease-out-quart),
            transform 220ms var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart);
    }

    .chart-row:hover .chart-play,
    .chart-row:focus-within .chart-play {
        opacity: 1;
        transform: none;
    }

    .chart-row:hover .chart-play:hover {
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    /* Favorites */
    .loved-section {
        padding: 4px 0 0;
        border: 0;
        border-radius: 0;
        background: none;
        box-shadow: none;
    }

    .loved-list {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(min(100%, 340px), 1fr));
        gap: 2px 16px;
    }

    .loved-row {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
        padding: 6px 8px;
        border-radius: var(--radius-sm);
        cursor: pointer;
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .loved-row:hover {
        background: var(--bg-hover);
    }

    .loved-row.current {
        background: var(--accent-soft);
    }

    .loved-row.current .loved-title {
        color: var(--accent-text);
    }

    .loved-idx {
        width: 22px;
        display: inline-flex;
        justify-content: flex-end;
        font-size: 12px;
        color: var(--text-muted);
        flex-shrink: 0;
    }

    .loved-meta {
        flex: 1;
        min-width: 0;
    }

    .loved-title {
        font-size: 13.5px;
        font-weight: 600;
    }

    .loved-sub {
        display: flex;
        gap: 12px;
        min-width: 0;
        font-size: 12px;
        color: var(--text-secondary);
    }

    .loved-album {
        color: var(--text-muted);
    }

    .loved-heart {
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-muted);
        flex-shrink: 0;
        opacity: 0;
        transition:
            opacity var(--dur-fast) ease,
            color var(--dur-fast) ease,
            background-color var(--dur-fast) ease;
    }

    .loved-heart :global(svg) {
        transition: transform 220ms var(--ease-spring);
    }

    .loved-row:hover .loved-heart,
    .loved-row:focus-within .loved-heart,
    .loved-heart:focus-visible {
        opacity: 1;
    }

    @media (hover: hover) {
        .loved-heart:hover {
            color: var(--color-love);
            background: var(--bg-active);
        }

        .loved-heart:hover :global(svg) {
            transform: scale(1.18);
        }
    }

    @media (hover: none) {
        .loved-heart {
            opacity: 1;
        }
    }

    .loved-dur {
        font-size: 12px;
        color: var(--text-muted);
        flex-shrink: 0;
    }

    .loved-empty {
        padding: 18px 20px;
        border-radius: var(--radius-md);
        background: color-mix(in oklab, var(--bg-elevated) 60%, transparent);
        color: var(--text-secondary);
        font-size: 13.5px;
    }

    /* Empty library */
    .empty-home {
        flex: 1;
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 56px;
        padding: 24px;
        flex-wrap: wrap;
    }

    .empty-copy {
        max-width: 430px;
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 14px;
    }

    .empty-copy :global(.empty-brand) {
        color: var(--text-primary);
    }

    .empty-title {
        font-size: 32px;
        font-weight: 700;
        letter-spacing: -0.025em;
        line-height: 1.12;
    }

    .empty-lede {
        font-size: 15px;
        line-height: 1.55;
        color: var(--text-secondary);
        text-wrap: pretty;
    }

    .empty-notes {
        list-style: none;
        display: flex;
        flex-direction: column;
        gap: 2px;
        max-width: 360px;
        border-radius: var(--radius-lg);
        background: color-mix(in oklab, var(--bg-elevated) 60%, transparent);
        padding: 6px;
    }

    .empty-notes li {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px 14px;
        font-size: 13.5px;
        line-height: 1.4;
        color: var(--text-secondary);
    }

    .empty-notes :global(svg) {
        flex-shrink: 0;
        color: var(--accent-text);
    }

    .mobile-more-btn {
        display: none;
    }

    @media (max-width: 1080px) {
        .quick-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }
    }

    @media (hover: none) {
        .card-play {
            display: none;
        }
    }

    @media (max-width: 1000px) {
        .head-tools {
            display: flex;
            flex-shrink: 0;
        }
    }

    @media (max-width: 768px) {
        .home-view {
            padding: 12px 16px 28px;
            overflow-x: clip;
            max-width: 100%;
        }

        .top-wash {
            height: 360px;
            background:
                linear-gradient(
                    180deg,
                    color-mix(in oklab, var(--ambient) 72%, transparent) 0%,
                    transparent 100%
                ),
                radial-gradient(
                    60% 42% at 100% 0%,
                    color-mix(in oklab, var(--accent-soft) 70%, transparent),
                    transparent 72%
                );
        }

        .home-inner {
            gap: 22px;
            min-width: 0;
            max-width: 100%;
        }

        .masthead {
            align-items: flex-start;
            gap: 12px;
            padding-bottom: 10px;
        }

        .masthead-copy {
            gap: 4px;
        }

        .masthead-side {
            gap: 8px;
            align-self: flex-start;
        }

        .masthead-stats {
            display: none;
        }

        /* The phone drops the eyebrow and lets the greeting be the masthead. */
        .masthead-kicker {
            display: none;
        }

        h1 {
            font-family: var(--font-display);
            font-size: 34px;
            font-weight: 500;
            letter-spacing: -0.02em;
            line-height: 1.06;
        }

        .masthead-date {
            font-size: 12.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
        }

        .lead-overline {
            font-size: 12px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
        }

        /* The phone keeps the artist line; the album name moves to the track screen. */
        .lead-sep,
        .lead-album-inline {
            display: none;
        }

        .section-index,
        .section-note {
            display: none;
        }

        .section-head {
            padding-bottom: 8px;
        }

        h2 {
            font-size: 17px;
            letter-spacing: -0.015em;
        }

        .section-action {
            min-height: 44px;
            padding: 0 16px;
        }

        /* Phone: the split hero keeps the cover as a small print on the right. */
        .lead {
            gap: 14px;
            padding: 14px;
            min-height: 0;
            border-radius: var(--radius-lg);
        }

        .lead-art {
            flex: 0 0 104px;
        }

        .lead-copy {
            gap: 3px;
        }

        .lead-title {
            font-size: 20px;
            line-height: 1.1;
            -webkit-line-clamp: 2;
            line-clamp: 2;
        }

        .lead-artist {
            font-size: 12.5px;
            gap: 5px;
        }

        .lead-progress,
        .lead-time {
            display: none;
        }

        .lead-actions .btn-ghost {
            display: none;
        }

        .lead-actions {
            margin-top: 9px;
            gap: 8px;
        }

        .lead-love {
            width: 44px;
            height: 44px;
        }

        .lead-play-circle {
            width: 44px;
            height: 44px;
        }

        .quick-grid {
            gap: 8px;
            margin-top: -8px;
        }

        .rail-nav {
            display: none;
        }

        .shelf-rail {
            gap: 12px;
            margin-inline: -16px;
            padding-inline: 16px;
            scroll-padding-inline: 16px;
            scroll-snap-type: x mandatory;
            scrollbar-width: none;
        }

        .rail-card {
            flex: 0 0 148px;
            width: 148px;
        }

        .rail-card.feature {
            flex-basis: 226px;
            width: 226px;
        }

        /* Solid scrim: no live blur per card while the rail snaps and scrolls. */
        .rail-index {
            background: color-mix(in srgb, #000 46%, transparent);
            backdrop-filter: none;
            -webkit-backdrop-filter: none;
        }

        .rail-card.feature .card-title {
            font-size: 16px;
        }

        .card-title {
            font-size: 13.5px;
        }

        .card-sub {
            font-size: 12px;
        }

        .chart-row {
            gap: 10px;
            min-height: 54px;
            padding: 6px 2px;
        }

        .chart-rank {
            width: 28px;
            font-size: 17px;
        }

        .chart-plays {
            min-width: 30px;
        }

        .chart-play {
            display: none;
        }

        .loved-section {
            padding: 0;
            border: 0;
            background: none;
        }

        .loved-row {
            min-height: 56px;
            padding: 6px;
        }

        .loved-idx,
        .loved-heart {
            display: none;
        }

        .mobile-more-btn {
            display: grid;
            place-items: center;
            width: 44px;
            height: 44px;
            border-radius: 50%;
            color: var(--text-muted);
            flex-shrink: 0;
        }

        .empty-home {
            flex-direction: column;
            align-items: stretch;
            justify-content: flex-start;
            gap: 20px;
            padding: 8px 0 0;
        }

        .empty-copy {
            max-width: none;
            gap: 12px;
        }

        .empty-copy :global(.empty-brand) {
            color: var(--text-primary);
        }

        .empty-copy :global(.btn-primary) {
            width: 100%;
            min-height: 48px;
            justify-content: center;
            border-radius: 12px;
        }

        .empty-title {
            font-family: var(--font-display);
            font-size: 28px;
            font-weight: 500;
            letter-spacing: -0.015em;
        }

        .empty-lede {
            font-size: 14.5px;
        }

        /* Hairline rows instead of a card inside the empty screen. */
        .empty-notes {
            max-width: none;
            width: 100%;
            gap: 0;
            margin-top: 2px;
            padding: 0;
            border-radius: 0;
            background: transparent;
            border-top: 1px solid var(--border-subtle);
        }

        .empty-notes li {
            padding: 13px 0;
            border-bottom: 1px solid var(--border-subtle);
            font-size: 13.5px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .home-inner.stagger-enter > *,
        .home-inner.stagger-enter .lead-copy > *,
        .home-inner.stagger-enter .lead-art,
        .home-inner.stagger-enter .rail-card,
        .home-inner.stagger-enter .chart-row,
        .home-inner.stagger-enter .section-head::after {
            animation: none;
        }

        .btn-primary:hover,
        .btn-primary:hover :global(svg),
        .btn-ghost:hover,
        .btn-ghost:hover :global(svg),
        .lead-love:hover :global(svg),
        .lead:hover .lead-art-img,
        .lead:hover .lead-art::before,
        .lead:hover .lead-art::after,
        .quick-tile:hover,
        .quick-tile:hover :global(.cover-art img),
        .quick-tile:hover :global(.cover-art .placeholder),
        .artist-chip:hover,
        .artist-chip:hover .artist-avatar img,
        .section-action:hover :global(svg),
        .rail-btn:hover :global(svg),
        .loved-heart:hover :global(svg) {
            transform: none;
        }
    }
</style>
