<script lang="ts">
    import {
        Cast,
        Copy,
        Disc3,
        FolderOpen,
        Heart,
        ListEnd,
        ListPlus,
        ListStart,
        Play,
        Star,
        UserRound,
    } from 'lucide-svelte';
    import { tick } from 'svelte';
    import { formatTrackArtist, playOnPairedPcCmd, revealInFolderCmd } from '../api';
    import { isAndroidUA } from '../mobile';
    import { appStore } from '../stores/app.svelte';

    let track = $derived(appStore.contextMenuTrack);
    let pos = $derived(appStore.contextMenuPos);
    let isOpen = $derived(Boolean(track && pos));
    let playlistSubOpen = $state(false);
    let menuEl = $state<HTMLDivElement | null>(null);

    $effect(() => {
        if (!isOpen) return;
        const previous =
            document.activeElement instanceof HTMLElement ? document.activeElement : null;
        void tick().then(() => {
            const firstItem = menuEl?.querySelector<HTMLElement>('[role="menuitem"]');
            (firstItem ?? menuEl)?.focus();
        });
        return () => {
            previous?.focus?.();
        };
    });

    function handleMenuKeydown(e: KeyboardEvent) {
        if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            close();
            return;
        }
        if (!menuEl) return;
        if (
            e.key !== 'ArrowDown' &&
            e.key !== 'ArrowUp' &&
            e.key !== 'Home' &&
            e.key !== 'End'
        ) {
            return;
        }
        const items = Array.from(
            menuEl.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])'),
        ).filter((el) => el.getClientRects().length > 0);
        if (items.length === 0) return;
        e.preventDefault();
        const cur = items.indexOf(document.activeElement as HTMLElement);
        let next = 0;
        if (e.key === 'ArrowDown') next = cur >= 0 ? (cur + 1) % items.length : 0;
        else if (e.key === 'ArrowUp') next = cur >= 0 ? (cur - 1 + items.length) % items.length : items.length - 1;
        else if (e.key === 'Home') next = 0;
        else if (e.key === 'End') next = items.length - 1;
        items[next]?.focus();
    }

    // Clamp menu position inside viewport so it never clips offscreen
    let clampedPos = $derived.by(() => {
        if (!pos) return { left: 0, top: 0 };
        const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
        const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
        const menuW = 224;
        const menuH = 340;
        return {
            left: Math.max(8, Math.min(pos.x, vw - menuW - 8)),
            top: Math.max(8, Math.min(pos.y, vh - menuH - 8)),
        };
    });

    // External closes (App's Escape/back) bypass close(); reset the submenu whenever the track changes.
    $effect(() => {
        void track;
        playlistSubOpen = false;
    });

    function close() {
        playlistSubOpen = false;
        appStore.closeTrackContextMenu();
    }

    function handlePlayNow() {
        if (!track) return;
        const t = track;
        const list = appStore.contextMenuList;
        close();
        void appStore.playTrack(t, list);
    }

    function handlePlayNext() {
        if (!track) return;
        const t = track;
        close();
        appStore.playNext(t);
    }

    function handleAddToQueue() {
        if (!track) return;
        const t = track;
        close();
        appStore.addToQueue(t);
    }

    function handleToggleLove() {
        if (!track) return;
        const t = track;
        close();
        void appStore.toggleTrackLove(t);
    }

    // Half-star from pointer position; keyboard activation (detail 0) rates the full star.
    function rateTrack(event: MouseEvent, star: number) {
        if (!track) return;
        const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const half = event.detail > 0 && event.clientX < rect.left + rect.width / 2;
        const value = (star - 1) * 2 + (half ? 1 : 2);
        void appStore.setTrackRatingValue(
            track,
            value === appStore.trackRating(track) ? 0 : value,
        );
    }

    function starFill(star: number): number {
        const rating = track ? appStore.trackRating(track) : 0;
        if (rating >= star * 2) return 100;
        if (rating >= star * 2 - 1) return 50;
        return 0;
    }

    function handleGoToArtist() {
        if (!track) return;
        const primary = track.artists[0] ?? track.albumArtists[0] ?? '';
        close();
        if (primary) appStore.goToArtist(primary);
    }

    function handleGoToAlbum() {
        if (!track) return;
        const key = track.albumKey;
        close();
        if (key) appStore.goToAlbum(key);
    }

    async function handleShowInExplorer() {
        if (!track) return;
        const path = track.path;
        close();
        try {
            await revealInFolderCmd(path);
        } catch {
            appStore.showToast('No se pudo abrir la ubicación del archivo');
        }
    }

    // Phone remote: mirrors the same track on the paired PC (path travels
    // mirror-relative and the PC resolves it against its own manifest).
    async function handlePlayOnPc() {
        if (!track) return;
        const path = track.path;
        close();
        try {
            await playOnPairedPcCmd(path);
            appStore.showToast('Reproduciendo en el PC');
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err ?? '').trim();
            appStore.showToast(msg || 'No se pudo reproducir en el PC');
        }
    }

    async function handleCopyInfo() {
        if (!track) return;
        const info = `${track.title || track.fileName} — ${formatTrackArtist(track)}${
            track.albumTitle ? ` (${track.albumTitle})` : ''
        }`;
        close();
        try {
            await navigator.clipboard.writeText(info);
            appStore.showToast('Información de la canción copiada');
        } catch {
            appStore.showToast('Portapapeles no disponible');
        }
    }

    function handleAddToPlaylist(playlistId: string, playlistName: string) {
        if (!track) return;
        void appStore.addTrackToCustomPlaylist(playlistId, track.id);
        close();
        appStore.showToast(`Agregada a "${playlistName}"`);
    }
</script>

{#if track && pos}
    <div
        class="ctx-backdrop"
        role="presentation"
        onclick={close}
        oncontextmenu={(e) => {
            e.preventDefault();
            close();
        }}
    >
        <div
            bind:this={menuEl}
            class="ctx-menu ciacco-menu-content"
            role="menu"
            tabindex="-1"
            style="left: {clampedPos.left}px; top: {clampedPos.top}px; --ctx-max-h: calc(100vh - {clampedPos.top}px - 8px);"
            onclick={(e) => e.stopPropagation()}
            onkeydown={handleMenuKeydown}
        >
            <div class="ctx-track-head">
                <div class="ctx-title truncate">{track.title || track.fileName}</div>
                <div class="ctx-sub truncate">{formatTrackArtist(track)}</div>
            </div>

            <div class="ctx-sep"></div>

            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handlePlayNow}>
                <span class="item-left"><Play size={13} /><span>Reproducir ahora</span></span>
            </button>
            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handlePlayNext}>
                <span class="item-left"><ListStart size={13} /><span>Reproducir a continuación</span></span>
            </button>
            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handleAddToQueue}>
                <span class="item-left"><ListEnd size={13} /><span>Agregar a la cola</span></span>
            </button>

            <div class="ctx-sep"></div>

            <button
                class="ciacco-menu-item ctx-item"
                role="menuitem"
                onclick={() => {
                    playlistSubOpen = !playlistSubOpen;
                }}
            >
                <span class="item-left"><ListPlus size={13} /><span>Guardar en playlist</span></span>
                <span class="ctx-hint">{appStore.customPlaylists.length}</span>
            </button>

            {#if playlistSubOpen}
                <div class="pl-sublist">
                    {#if appStore.customPlaylists.length === 0}
                        <div class="pl-empty">Todavía no hay listas</div>
                    {:else}
                        {#each appStore.customPlaylists as pl (pl.id)}
                            <button
                                class="ciacco-menu-item ctx-sub-item truncate"
                                role="menuitem"
                                onclick={() => handleAddToPlaylist(pl.id, pl.name)}
                            >
                                + {pl.name}
                            </button>
                        {/each}
                    {/if}
                </div>
            {/if}

            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handleToggleLove}>
                <span class="item-left">
                    <Heart size={13} fill={appStore.trackLove(track) === 1 ? 'currentColor' : 'none'} />
                    <span>{appStore.trackLove(track) === 1 ? 'Quitar de Me gusta' : 'Agregar a Me gusta'}</span>
                </span>
            </button>

            <div class="ctx-rating" role="group" aria-label="Calificación">
                {#each [1, 2, 3, 4, 5] as star (star)}
                    <button
                        class="ctx-star"
                        aria-label="Calificar con {star} de 5 estrellas"
                        onclick={(e) => rateTrack(e, star)}
                    >
                        <span class="ctx-star-glyph">
                            <Star size={14} />
                            <span
                                class="ctx-star-full"
                                style="width: {starFill(star)}%"
                                aria-hidden="true"
                            >
                                <Star size={14} fill="currentColor" />
                            </span>
                        </span>
                    </button>
                {/each}
            </div>

            <div class="ctx-sep"></div>

            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handleGoToArtist}>
                <span class="item-left"><UserRound size={13} /><span>Ir al artista</span></span>
            </button>
            <button class="ciacco-menu-item ctx-item" role="menuitem" onclick={handleGoToAlbum}>
                <span class="item-left"><Disc3 size={13} /><span>Ir al álbum</span></span>
            </button>

            <div class="ctx-sep"></div>

            {#if isAndroidUA && appStore.savedSyncPairing}
                <button
                    class="ciacco-menu-item ctx-item"
                    role="menuitem"
                    onclick={() => void handlePlayOnPc()}
                >
                    <span class="item-left"><Cast size={13} /><span>Reproducir en el PC</span></span>
                </button>
            {/if}
            {#if !isAndroidUA}
                <button
                    class="ciacco-menu-item ctx-item"
                    role="menuitem"
                    onclick={() => void handleShowInExplorer()}
                >
                    <span class="item-left"><FolderOpen size={13} /><span>Mostrar en el Explorador</span></span>
                </button>
            {/if}
            <button
                class="ciacco-menu-item ctx-item"
                role="menuitem"
                onclick={() => void handleCopyInfo()}
            >
                <span class="item-left"><Copy size={13} /><span>Copiar información de la canción</span></span>
            </button>
        </div>
    </div>
{/if}

<style>
    .ctx-backdrop {
        position: fixed;
        inset: 0;
        z-index: 240;
    }

    .ctx-menu {
        position: fixed;
        width: 224px;
        max-width: 224px;
        max-height: var(--ctx-max-h, calc(100vh - 16px));
        overflow-y: auto;
        padding: 5px;
        animation: dp-fade-scale-in 120ms var(--ease-out-quart) both;
        transform-origin: top left;
        outline: none;
    }

    .ctx-track-head {
        padding: 5px 8px 6px;
    }

    .ctx-title {
        font-size: 12px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .ctx-sub {
        font-size: 11px;
        color: var(--text-muted);
    }

    .ctx-sep {
        height: 1px;
        background: var(--border-subtle);
        margin: 4px 2px;
    }

    .ctx-item {
        justify-content: space-between;
    }

    .ctx-rating {
        display: flex;
        align-items: center;
        padding: 2px 8px 4px;
    }

    .ctx-star {
        width: 26px;
        height: 30px;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
    }

    .ctx-star-glyph {
        position: relative;
        display: block;
        width: 14px;
        height: 14px;
        pointer-events: none;
    }

    .ctx-star-glyph :global(svg) {
        display: block;
    }

    .ctx-star-full {
        position: absolute;
        left: 0;
        top: 0;
        height: 100%;
        overflow: hidden;
        color: var(--accent-text);
    }

    .item-left {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }

    .ctx-hint {
        font-size: 11px;
        color: var(--text-muted);
    }

    .pl-sublist {
        margin: 2px 0 4px 12px;
        padding-left: 6px;
        border-left: 1px solid var(--border-subtle);
        max-height: 130px;
        overflow-y: auto;
        display: flex;
        flex-direction: column;
        gap: 1px;
        animation: dp-menu-in var(--dur-fast) var(--ease-out-quart) both;
        transform-origin: top left;
    }

    .ctx-sub-item {
        font-size: 12px;
        padding: 4px 8px;
    }

    .pl-empty {
        padding: 4px 8px;
        font-size: 11.5px;
        color: var(--text-muted);
    }

    @media (max-width: 768px) {
        .ctx-backdrop {
            background: rgba(0, 0, 0, 0.48);
            display: flex;
            align-items: flex-end;
            animation: dp-scrim-in 160ms var(--ease-out-quart) both;
        }

        .ctx-menu {
            position: fixed;
            left: 0 !important;
            right: 0;
            top: auto !important;
            bottom: 0;
            width: 100%;
            max-width: 100%;
            max-height: 82vh;
            overflow-y: auto;
            border-radius: var(--radius-xl) var(--radius-xl) 0 0;
            border-bottom: none;
            padding: 12px 10px calc(14px + var(--safe-bottom));
            animation: dp-sheet-up 200ms var(--ease-out-quart) both;
        }

        .ctx-track-head {
            padding: 6px 12px 10px;
        }

        .ctx-title {
            font-size: 14.5px;
        }

        .ctx-sub {
            font-size: 12.5px;
        }

        .ctx-sub-item {
            min-height: 44px;
            font-size: 13.5px;
        }

        .ctx-star {
            width: 44px;
            height: 44px;
        }
    }
</style>
