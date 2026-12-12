<script lang="ts">
    import { createVirtualizer } from '@tanstack/svelte-virtual';
    import {
        ArrowLeft,
        ChevronRight,
        ListMusic,
        Pencil,
        Play,
        Plus,
        Shuffle,
        Trash2,
    } from 'lucide-svelte';
    import { untrack } from 'svelte';
    import { onDestroy } from 'svelte';
    import { flip } from 'svelte/animate';
    import { formatTrackArtist, getPlaylistEntries } from '../api';
    import CoverArt from '../components/CoverArt.svelte';
    import TrackRow from '../components/TrackRow.svelte';
    import { isMobile, isMobileViewport, prefersReducedMotion } from '../mobile';
    import { pathKey, playlistTracks } from '../playlist-match';
    import { appStore } from '../stores/app.svelte';
    import type { CustomPlaylist, Playlist, Track } from '../types';

    let newPlaylistName = $state('');
    let trackPickerQuery = $state('');
    let pickerQueryDebounced = $state('');
    let showTrackPicker = $state(false);
    let mobileDetailOpen = $state(false);
    let renamingPlaylistId = $state<string | null>(null);
    let renameDraft = $state('');

    // Backend (.m3u) playlists are read on demand and never edited in place.
    let backendPath = $state<string | null>(null);
    let backendTracks = $state.raw<Track[]>([]);
    let backendLoading = $state(false);
    let backendRequest = 0; // plain token: stale responses from an earlier click are dropped

    let selectedCustom = $derived<CustomPlaylist | null>(
        appStore.selectedPlaylistId
            ? appStore.customPlaylists.find((p) => p.id === appStore.selectedPlaylistId) ?? null
            : appStore.customPlaylists[0] ?? null,
    );

    let selectedBackend = $derived<Playlist | null>(
        backendPath
            ? appStore.backendPlaylists.find((p) => p.path === backendPath) ?? null
            : null,
    );

    // Android back: close the mobile playlist detail before leaving the section.
    const viewBack = (): boolean => {
        if (!mobileDetailOpen || (!selectedCustom && !selectedBackend) || !isMobileViewport())
            return false;
        mobileDetailOpen = false;
        return true;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => appStore.clearViewBack(viewBack));

    let trackByPath = $derived.by(() => {
        const m = new Map<string, Track>();
        for (const t of appStore.tracks) m.set(pathKey(t.path), t);
        return m;
    });

    let selectedTracks = $derived<Track[]>(
        selectedCustom
            ? selectedCustom.trackPaths
                  .map((path) => trackByPath.get(pathKey(path)))
                  .filter((t): t is Track => t !== undefined)
            : [],
    );

    let displayedTracks = $derived<Track[]>(selectedBackend ? backendTracks : selectedTracks);

    async function openBackend(playlist: Playlist): Promise<void> {
        backendPath = playlist.path;
        mobileDetailOpen = true;
        showTrackPicker = false;
        backendLoading = true;
        // Never let the previous playlist's tracks answer for the new one while its
        // entries load (Import/Play buttons render from backendTracks).
        backendTracks = [];
        const request = ++backendRequest;
        try {
            const entries = await getPlaylistEntries(playlist.path);
            if (request !== backendRequest) return;
            backendTracks = playlistTracks(entries, appStore.tracks);
        } catch {
            if (request !== backendRequest) return;
            backendTracks = [];
            appStore.showToast('No se pudo abrir la lista');
        } finally {
            if (request === backendRequest) backendLoading = false;
        }
    }

    async function importBackend(): Promise<void> {
        if (!selectedBackend) return;
        const created = await appStore.createCustomPlaylistFromPaths(
            selectedBackend.name,
            backendTracks.map((t) => t.path),
        );
        if (!created) return;
        backendPath = null;
        backendTracks = [];
    }

    // Same count as the detail header: only paths that still resolve to a library track.
    let playlistCounts = $derived.by(() => {
        const counts = new Map<string, number>();
        for (const pl of appStore.customPlaylists) {
            let resolved = 0;
            for (const path of pl.trackPaths) {
                if (trackByPath.has(pathKey(path))) resolved++;
            }
            counts.set(pl.id, resolved);
        }
        return counts;
    });

    // Debounce the picker filter so typing does not refilter the whole library per keystroke.
    $effect(() => {
        const query = trackPickerQuery;
        const id = setTimeout(() => {
            pickerQueryDebounced = query;
        }, 120);
        return () => clearTimeout(id);
    });

    let pickerTracks = $derived.by(() => {
        const q = pickerQueryDebounced.trim().toLowerCase();
        const existing = new Set((selectedCustom?.trackPaths ?? []).map(pathKey));
        const filtered = appStore.tracks.filter((t) => {
            if (existing.has(pathKey(t.path))) return false;
            if (!q) return true;
            return (
                t.title.toLowerCase().includes(q) ||
                formatTrackArtist(t).toLowerCase().includes(q) ||
                t.albumTitle.toLowerCase().includes(q)
            );
        });
        return filtered.slice(0, 60);
    });

    function handleCreate(e: Event) {
        e.preventDefault();
        const name = newPlaylistName.trim();
        if (!name) return;
        newPlaylistName = '';
        void appStore.createCustomPlaylist(name);
    }

    function handleDeletePlaylist(pl: CustomPlaylist): void {
        const index = appStore.customPlaylists.findIndex((p) => p.id === pl.id);
        if (index < 0) return;
        const wasSelected = appStore.selectedPlaylistId === pl.id;
        void appStore.deleteCustomPlaylist(pl.id);
        appStore.showToast(
            `Lista "${pl.name}" eliminada`,
            {
                label: 'Deshacer',
                run: () => void appStore.restoreCustomPlaylist(pl, index, wasSelected),
            },
            5000,
        );
    }

    function beginRename(pl: CustomPlaylist): void {
        renamingPlaylistId = pl.id;
        renameDraft = pl.name;
    }

    function commitRename(): void {
        const playlist = appStore.customPlaylists.find((p) => p.id === renamingPlaylistId);
        const name = renameDraft.trim();
        renamingPlaylistId = null;
        if (!playlist || !name || name === playlist.name) return;
        void appStore.renameCustomPlaylist(playlist.id, name);
    }

    function focusRenameInput(node: HTMLInputElement): void {
        node.focus();
        node.select();
    }

    // A saved queue can hold thousands of tracks: render only the visible rows.
    let trackListEl = $state<HTMLDivElement | null>(null);
    const trackRowHeight = () => (isMobile() ? 54 : 46);
    const trackVirtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
        count: 0,
        getScrollElement: () => trackListEl,
        estimateSize: trackRowHeight,
        overscan: 8,
    });
    let lastTrackCount = -1;
    let lastTrackListEl: HTMLDivElement | null = null;

    $effect(() => {
        const count = displayedTracks.length;
        const el = trackListEl;
        if (count === lastTrackCount && el === lastTrackListEl) return;
        lastTrackCount = count;
        lastTrackListEl = el;
        untrack(() => {
            $trackVirtualizer.setOptions({ count, estimateSize: trackRowHeight });
            $trackVirtualizer.measure();
        });
    });
</script>

<section
    class="playlists-split"
    class:mobile-detail={mobileDetailOpen && Boolean(selectedCustom || selectedBackend)}
>
    <aside class="sidebar-col">
        <div class="pane-head">
            <div class="head-left">
                <span class="pane-kicker">Tu música <span class="pane-index">06</span></span>
                <div class="title-row">
                    <h1 class="pane-title">Listas</h1>
                    <span class="pane-count">{appStore.customPlaylists.length}</span>
                </div>
            </div>
        </div>

        <form class="create-form" onsubmit={handleCreate}>
            <input
                type="text"
                class="name-input"
                aria-label="Nombre de la nueva lista"
                placeholder="Nombre de la nueva lista…"
                bind:value={newPlaylistName}
            />
            <button
                type="submit"
                class="create-btn accent-transition"
                aria-label="Crear lista"
                title="Crear lista"
                disabled={!newPlaylistName.trim()}
            >
                <Plus size={15} />
            </button>
        </form>

        <div class="pl-list">
            {#each appStore.customPlaylists as pl, i (pl.id)}
                {@const playCount = playlistCounts.get(pl.id) ?? 0}
                <div
                    class="pl-item atomic-rise"
                    style="--i:{i};"
                    class:active={!selectedBackend && selectedCustom?.id === pl.id}
                    animate:flip={{ duration: prefersReducedMotion() ? 0 : 160 }}
                    role="button"
                    tabindex="0"
                    onclick={() => {
                        appStore.selectedPlaylistId = pl.id;
                        backendPath = null;
                        backendTracks = [];
                        showTrackPicker = false;
                        mobileDetailOpen = true;
                    }}
                    ondblclick={() => {
                        const list = pl.trackPaths
                            .map((path) => trackByPath.get(pathKey(path)))
                            .filter((t): t is Track => t !== undefined);
                        if (list.length > 0)
                            void appStore.playTracks(list, 0, `Lista · ${pl.name}`);
                    }}
                    onkeydown={(e) => {
                        if (e.target !== e.currentTarget) return;
                        if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            appStore.selectedPlaylistId = pl.id;
                            backendPath = null;
                            backendTracks = [];
                            showTrackPicker = false;
                            mobileDetailOpen = true;
                        }
                    }}
                >
                    <ListMusic size={15} />
                    <div class="pl-meta">
                        <div class="pl-name truncate">{pl.name}</div>
                        <div class="pl-count">{playCount} {playCount === 1 ? 'canción' : 'canciones'}</div>
                    </div>
                    <button
                        class="del-btn"
                        title="Eliminar lista"
                        aria-label={`Eliminar ${pl.name}`}
                        onclick={(e) => {
                            e.stopPropagation();
                            handleDeletePlaylist(pl);
                        }}
                    >
                        <Trash2 size={13} />
                    </button>
                    <ChevronRight size={15} class="mobile-chevron" />
                </div>
            {/each}

            {#if appStore.backendPlaylists.length > 0}
                <div class="section-divider">Listas de la biblioteca</div>
                {#each appStore.backendPlaylists as bpl, i (bpl.path)}
                    <div
                        class="pl-item atomic-rise"
                        style="--i:{i};"
                        class:active={selectedBackend?.path === bpl.path}
                        animate:flip={{ duration: prefersReducedMotion() ? 0 : 160 }}
                        role="button"
                        tabindex="0"
                        onclick={() => void openBackend(bpl)}
                        onkeydown={(e) => {
                            if (e.target !== e.currentTarget) return;
                            if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                void openBackend(bpl);
                            }
                        }}
                    >
                        <ListMusic size={15} />
                        <div class="pl-meta">
                            <div class="pl-name truncate">{bpl.name}</div>
                            <div class="pl-count">{bpl.trackCount} {bpl.trackCount === 1 ? 'canción' : 'canciones'}, {bpl.folderName}</div>
                        </div>
                        <ChevronRight size={15} class="mobile-chevron" />
                    </div>
                {/each}
            {/if}
        </div>
    </aside>

    <div class="detail-col">
        {#if selectedCustom || selectedBackend}
            <div class="mobile-back-bar">
                <button
                    class="mobile-back-btn"
                    onclick={() => {
                        mobileDetailOpen = false;
                    }}
                >
                    <ArrowLeft size={18} />
                    <span>Listas</span>
                </button>
            </div>
            <div class="detail-header">
                <div class="detail-title">
                    <span class="detail-kicker">Lista</span>
                    {#if selectedCustom && renamingPlaylistId === selectedCustom.id}
                        <input
                            class="rename-input"
                            aria-label="Nombre de la lista"
                            bind:value={renameDraft}
                            use:focusRenameInput
                            onkeydown={(e) => {
                                if (e.key === 'Enter') commitRename();
                                if (e.key === 'Escape') renamingPlaylistId = null;
                            }}
                            onblur={commitRename}
                        />
                    {:else}
                        <h2>{selectedBackend?.name ?? selectedCustom?.name}</h2>
                    {/if}
                    <p class="sub">
                        {#if selectedBackend}
                            {backendTracks.length}
                            {backendTracks.length === 1 ? 'canción' : 'canciones'}, {selectedBackend
                                .folderName}
                        {:else}
                            {selectedTracks.length}
                            {selectedTracks.length === 1 ? 'canción' : 'canciones'}
                        {/if}
                    </p>
                </div>
                <div class="detail-actions">
                    {#if selectedBackend}
                        {#if backendTracks.length > 0}
                            <button class="secondary-btn" onclick={() => void importBackend()}>
                                <Plus size={13} />
                                <span>Importar</span>
                            </button>
                            <button
                                class="play-btn accent-transition"
                                onclick={() =>
                                    void appStore.playTracks(
                                        backendTracks,
                                        0,
                                        `Lista · ${selectedBackend.name}`,
                                    )}
                            >
                                <Play size={13} fill="currentColor" />
                                <span>Reproducir</span>
                            </button>
                            <button
                                class="shuffle-icon"
                                title="Reproducir lista en aleatorio"
                                aria-label="Reproducir lista en aleatorio"
                                onclick={() =>
                                    appStore.shufflePlay(
                                        backendTracks,
                                        `Lista · ${selectedBackend.name}`,
                                    )}
                            >
                                <Shuffle size={14} />
                            </button>
                        {/if}
                    {:else if selectedCustom}
                        <button
                            class="rename-icon"
                            title="Renombrar lista"
                            aria-label="Renombrar lista"
                            onclick={() => beginRename(selectedCustom)}
                        >
                            <Pencil size={13} />
                        </button>
                        <button
                            class="secondary-btn"
                            onclick={() => {
                                showTrackPicker = !showTrackPicker;
                            }}
                        >
                            <Plus size={13} />
                            <span>{showTrackPicker ? 'Listo' : 'Agregar canciones'}</span>
                        </button>
                        {#if selectedTracks.length > 0}
                            <button
                                class="play-btn accent-transition"
                                onclick={() =>
                                    void appStore.playTracks(
                                        selectedTracks,
                                        0,
                                        `Lista · ${selectedCustom.name}`,
                                    )}
                            >
                                <Play size={13} fill="currentColor" />
                                <span>Reproducir</span>
                            </button>
                            <button
                                class="shuffle-icon"
                                title="Reproducir lista en aleatorio"
                                aria-label="Reproducir lista en aleatorio"
                                onclick={() =>
                                    appStore.shufflePlay(
                                        selectedTracks,
                                        `Lista · ${selectedCustom.name}`,
                                    )}
                            >
                                <Shuffle size={14} />
                            </button>
                        {/if}
                    {/if}
                </div>
            </div>

            {#if !selectedBackend && selectedCustom && showTrackPicker}
                <div class="picker-panel">
                    <input
                        type="text"
                        class="picker-search"
                        aria-label="Buscar canciones para agregar"
                        placeholder="Filtra canciones de tu biblioteca para agregar…"
                        bind:value={trackPickerQuery}
                    />
                    <div class="picker-list">
                        {#if pickerTracks.length === 0}
                            <div class="picker-empty">No hay canciones que coincidan para agregar.</div>
                        {:else}
                            {#each pickerTracks as track (track.id)}
                                <div class="picker-row">
                                    <CoverArt artworkId={track.artworkId} size={30} rounded="sm" />
                                    <div class="picker-meta">
                                        <div class="truncate">{track.title || track.fileName}</div>
                                        <div class="picker-sub truncate">
                                            {formatTrackArtist(track)} · {track.albumTitle}
                                        </div>
                                    </div>
                                    <button
                                        class="add-track-btn"
                                        onclick={() =>
                                            void appStore.addTrackToCustomPlaylist(
                                                selectedCustom.id,
                                                track.id,
                                            )}
                                    >
                                        <Plus size={12} />
                                        <span>Agregar</span>
                                    </button>
                                </div>
                            {/each}
                        {/if}
                    </div>
                </div>
            {/if}

            {#if selectedBackend && backendLoading}
                <div class="empty">Cargando…</div>
            {:else if displayedTracks.length === 0}
                <div class="empty">
                    {#if selectedBackend}
                        Esta lista no tiene canciones que existan en tu biblioteca.
                    {:else}
                        Esta lista está vacía. Toca "Agregar canciones" arriba o usa el ícono + en Canciones.
                    {/if}
                </div>
            {:else}
                <div bind:this={trackListEl} class="track-list">
                    <div class="virtual-inner" style="height: {$trackVirtualizer.getTotalSize()}px;">
                        {#each $trackVirtualizer.getVirtualItems() as row (row.key)}
                            {@const track = displayedTracks[row.index]}
                            {#if track}
                                <TrackRow
                                    virtualized
                                    {track}
                                    index={row.index}
                                    list={displayedTracks}
                                    isCurrent={appStore.playback.currentTrack?.id === track.id}
                                    paused={!appStore.playback.isPlaying ||
                                        appStore.playback.isPaused}
                                    cover="always"
                                    onRemove={selectedBackend
                                        ? undefined
                                        : () =>
                                              void appStore.removeTrackFromCustomPlaylist(
                                                  selectedCustom!.id,
                                                  track.id,
                                              )}
                                    style="height: {row.size}px; transform: translate3d(0, {row.start}px, 0);"
                                />
                            {/if}
                        {/each}
                    </div>
                </div>
            {/if}
        {:else}
            <div class="empty">Crea una lista a la izquierda para organizar tus canciones favoritas.</div>
        {/if}
    </div>
</section>

<style>
    .playlists-split {
        display: grid;
        grid-template-columns: 260px 1fr;
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    .sidebar-col {
        background: var(--bg-side-pane);
        padding: 14px 10px;
        display: flex;
        flex-direction: column;
        gap: 10px;
        overflow: hidden;
    }

    .pane-head {
        display: flex;
        align-items: flex-end;
        padding: 2px 6px 9px;
        border-bottom: 1px solid var(--border-subtle);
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

    .detail-title {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .detail-kicker {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    h2 {
        font-size: 22px;
        font-weight: 700;
        letter-spacing: -0.024em;
        line-height: 1.15;
    }

    .sub {
        margin-top: 2px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.09em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .create-form {
        display: flex;
        gap: 6px;
        padding: 0 4px;
    }

    .name-input {
        flex: 1;
        height: 32px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-primary);
        outline: none;
        min-width: 0;
        font-size: 12.5px;
    }

    .name-input:focus {
        border-color: var(--accent-text);
    }

    .create-btn {
        width: 32px;
        height: 32px;
        border-radius: var(--radius-sm);
        background: var(--accent-color);
        color: var(--color-on-accent);
        display: grid;
        place-items: center;
        flex-shrink: 0;
    }

    .pl-list {
        flex: 1;
        overflow-y: auto;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .section-divider {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
        padding: 12px 8px 5px;
    }

    .pl-item {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 7px 10px;
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
        cursor: pointer;
    }

    .pl-item:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .pl-item.active {
        background: var(--accent-color-muted);
        color: var(--accent-text);
    }

    .pl-meta {
        flex: 1;
        min-width: 0;
    }

    .pl-name {
        font-size: 13px;
        font-weight: 500;
    }

    .pl-count {
        font-size: var(--type-meta);
        color: var(--text-secondary);
    }

    .del-btn {
        width: 24px;
        height: 24px;
        border-radius: var(--radius-sm);
        display: grid;
        place-items: center;
        color: var(--text-muted);
        opacity: 0;
    }

    .pl-item:hover .del-btn,
    .pl-item:focus-within .del-btn {
        opacity: 1;
    }

    .del-btn:hover {
        color: var(--color-danger);
    }

    .detail-col {
        background: transparent;
        padding: 16px 20px;
        display: flex;
        flex-direction: column;
        gap: 12px;
        overflow: hidden;
    }

    /* Desktop: the sidebar surface reaches the window frame; controls float over. */
    @media (min-width: 769px) {
        .sidebar-col {
            padding-top: calc(14px + var(--chrome-top));
        }

        .detail-col {
            padding-top: calc(16px + var(--chrome-top));
        }
    }

    .detail-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding-bottom: 10px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .detail-actions {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .secondary-btn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        padding: 5px 12px;
        border-radius: 999px;
        background: var(--bg-side-pane);
        border: 1px solid var(--border-subtle);
        font-size: 12px;
        font-weight: 500;
    }

    .secondary-btn:hover {
        border-color: var(--accent-text);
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
        font-weight: 500;
    }

    .shuffle-icon,
    .rename-icon {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
    }

    .shuffle-icon:hover,
    .rename-icon:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .rename-input {
        max-width: 100%;
        padding: 2px 8px;
        border: 1px solid var(--accent-text);
        border-radius: var(--radius-sm);
        background: var(--bg-primary);
        color: var(--text-primary);
        font-size: 22px;
        font-weight: 700;
        letter-spacing: -0.024em;
        outline: none;
    }

    .picker-panel {
        border: 1px solid var(--border-subtle);
        background: var(--bg-side-pane);
        border-radius: var(--radius-md);
        padding: 10px;
        display: flex;
        flex-direction: column;
        gap: 8px;
        max-height: 230px;
    }

    .picker-search {
        height: 30px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-primary);
        outline: none;
        font-size: 12.5px;
    }

    .picker-search:focus {
        border-color: var(--accent-text);
    }

    .picker-search:focus-visible {
        box-shadow: 0 0 0 2px var(--accent-ring);
    }

    .picker-list {
        overflow-y: auto;
        display: flex;
        flex-direction: column;
        gap: 3px;
    }

    .picker-row {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 5px 6px;
        border-radius: var(--radius-sm);
    }

    .picker-row:hover {
        background: var(--bg-hover);
    }

    .picker-meta {
        flex: 1;
        min-width: 0;
        font-size: 12.5px;
    }

    .picker-sub {
        font-size: 11px;
        color: var(--text-muted);
    }

    .add-track-btn {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 4px 10px;
        border-radius: var(--radius-sm);
        background: var(--accent-color-muted);
        color: var(--accent-text);
        font-size: 12px;
        font-weight: 500;
    }

    .picker-empty {
        padding: 16px;
        text-align: center;
        color: var(--text-muted);
        font-size: 12px;
    }

    .track-list {
        flex: 1;
        overflow-y: auto;
        overflow-anchor: none;
        contain: strict;
    }

    .virtual-inner {
        position: relative;
        width: 100%;
    }

    .empty {
        flex: 1;
        display: grid;
        place-items: center;
        color: var(--text-muted);
        text-align: center;
        padding: 24px;
    }

    .mobile-back-bar,
    :global(.mobile-chevron) {
        display: none;
    }

    @media (max-width: 768px) {
        .playlists-split {
            display: flex;
            flex-direction: column;
            overflow-x: clip;
            max-width: 100%;
            min-width: 0;
        }

        .playlists-split:not(.mobile-detail) .detail-col {
            display: none;
        }

        .playlists-split.mobile-detail .sidebar-col {
            display: none;
        }

        /* The revealed detail enters; back stays instant. */
        .playlists-split.mobile-detail .detail-col {
            animation: dp-view-enter 210ms var(--ease-out-quart) both;
        }

        .sidebar-col {
            flex: 1;
            background: var(--bg-primary);
            padding: 14px 16px 24px;
            min-width: 0;
            overflow-x: clip;
        }

        .sidebar-col .pane-head {
            padding: 0 0 10px;
        }

        .sidebar-col .pane-kicker,
        .detail-kicker {
            display: none;
        }

        .sidebar-col .pane-title,
        .detail-title h2 {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
            line-height: 1.05;
        }

        .detail-title .sub {
            font-size: 12.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
        }

        .section-divider {
            font-size: 12.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .name-input,
        .create-btn {
            height: 44px;
        }

        .create-btn {
            width: 44px;
        }

        .pl-item {
            min-height: 52px;
            padding: 8px 10px;
        }

        .del-btn {
            opacity: 1;
            width: 44px;
            height: 44px;
        }

        :global(.mobile-chevron) {
            display: block;
            color: var(--text-muted);
            flex-shrink: 0;
        }

        .detail-col {
            flex: 1;
            padding: 0 12px 16px;
        }

        /* Empty copy joins the top-aligned start-screen language. */
        .empty {
            place-items: start stretch;
            align-content: start;
            padding: 20px 4px 0;
            text-align: left;
        }

        .mobile-back-bar {
            display: flex;
            align-items: center;
            margin: 0 -12px;
            padding: 4px 6px;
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
        }

        .detail-header {
            flex-wrap: wrap;
            padding-top: 8px;
        }

        .secondary-btn,
        .play-btn {
            min-height: 44px;
        }

        /* Four controls don't fit one 296px row: wrap instead of clipping shuffle. */
        .detail-actions {
            flex-wrap: wrap;
        }

        .picker-search,
        .add-track-btn {
            min-height: 44px;
        }

        .shuffle-icon,
        .rename-icon {
            width: 44px;
            height: 44px;
            flex-shrink: 0;
        }
    }
</style>
