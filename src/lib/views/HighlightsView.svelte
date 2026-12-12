<script lang="ts">
    import BlurredArt from '../components/BlurredArt.svelte';
    import { Play, Sparkles } from 'lucide-svelte';
    import { formatAlbumArtist, resolveArtworkUrl } from '../api';
    import CoverArt from '../components/CoverArt.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Album } from '../types';

    interface Entry {
        album: Album;
        plays: number;
    }

    // The twelve most-played albums, ranked; ties fall back to the newest addition.
    let entries = $derived.by<Entry[]>(() => {
        void appStore.metaVersion;
        const plays = new Map<string, number>();
        for (const t of appStore.tracks) {
            if (!t.albumKey) continue;
            plays.set(t.albumKey, (plays.get(t.albumKey) ?? 0) + (t.playCount || 0));
        }
        return appStore.albums
            .map((album) => ({ album, plays: plays.get(album.albumKey) ?? 0 }))
            .sort((a, b) => b.plays - a.plays || b.album.dateAdded - a.album.dateAdded)
            .slice(0, 12);
    });

    let featured = $derived(entries.slice(0, 3));
    let rest = $derived(entries.slice(3));
    let currentAlbumKey = $derived(appStore.playback.currentTrack?.albumKey ?? null);
    let totalPlays = $derived(entries.reduce((sum, e) => sum + e.plays, 0));
    let backdropUrl = $derived(
        resolveArtworkUrl(
            appStore.playback.currentTrack?.artworkId ?? entries[0]?.album.artworkId ?? null,
        ),
    );
</script>

<section class="highlights-view">
    {#if backdropUrl}
        <BlurredArt src={backdropUrl} class="hl-backdrop" />
    {/if}
    <div class="hl-scrim" aria-hidden="true"></div>

    <div class="hl-content">
        <header class="hl-hero">
            <div class="hl-heading">
                <p class="hl-kicker"><Sparkles size={13} /> La selección</p>
                <h1>Destacados</h1>
                <p class="hl-sub">
                    {#if totalPlays > 0}
                        Tus doce álbumes más escuchados, ordenados por lo que suenan.
                    {:else}
                        Tus doce álbumes, listos para su primera reproducción.
                    {/if}
                </p>
            </div>
            {#if entries.length > 0}
                <div class="hl-total tabular-num">
                    <span class="hl-total-num">{totalPlays.toLocaleString()}</span>
                    <span class="hl-total-label">
                        {totalPlays === 1 ? 'reproducción' : 'reproducciones'}<br />acumuladas
                    </span>
                </div>
            {/if}
        </header>

        {#if entries.length === 0 && !appStore.libraryBusy}
            <div class="hl-empty">
                <Sparkles size={40} strokeWidth={1.2} />
                <h2>Todavía no hay nada aquí</h2>
                <p>Reproduce un álbum y entrará en esta selección.</p>
            </div>
        {:else}
            <div class="hl-featured">
                {#each featured as entry, i (entry.album.albumKey)}
                    <button
                        class="hl-feature"
                        class:on={entry.album.albumKey === currentAlbumKey}
                        style="--i:{i};"
                        aria-label={`Reproducir ${entry.album.title} de ${formatAlbumArtist(entry.album)}`}
                        onclick={() => appStore.playAlbum(entry.album)}
                    >
                        <span class="hl-feature-art">
                            <CoverArt
                                artworkId={entry.album.artworkId}
                                alt={entry.album.title}
                                rounded="md"
                            />
                            <span class="hl-feature-rank tabular-num"
                                >{String(i + 1).padStart(2, '0')}</span
                            >
                            <span class="hl-feature-veil">
                                <span class="hl-feature-play">
                                    <Play size={18} fill="currentColor" />
                                </span>
                            </span>
                        </span>
                        <span class="hl-feature-meta">
                            <span class="hl-feature-title truncate">{entry.album.title}</span>
                            <span class="hl-feature-artist truncate">{formatAlbumArtist(entry.album)}</span>
                            <span class="hl-feature-plays tabular-num">
                                {entry.plays > 0
                                    ? `${entry.plays.toLocaleString()} ${entry.plays === 1 ? 'reproducción' : 'reproducciones'}`
                                    : 'Aún sin reproducir'}
                            </span>
                        </span>
                    </button>
                {/each}
            </div>

            {#if rest.length > 0}
                <div class="hl-index">
                    {#each rest as entry, i (entry.album.albumKey)}
                        <button
                            class="hl-row"
                            class:on={entry.album.albumKey === currentAlbumKey}
                            style="--i:{i};"
                            aria-label={`Reproducir ${entry.album.title} de ${formatAlbumArtist(entry.album)}`}
                            onclick={() => appStore.playAlbum(entry.album)}
                        >
                            <span class="hl-row-rank tabular-num"
                                >{String(i + 4).padStart(2, '0')}</span
                            >
                            <CoverArt
                                artworkId={entry.album.artworkId}
                                alt={entry.album.title}
                                size={44}
                                rounded="sm"
                            />
                            <span class="hl-row-meta">
                                <span class="hl-row-title truncate">{entry.album.title}</span>
                                <span class="hl-row-artist truncate">{formatAlbumArtist(entry.album)}</span>
                            </span>
                            <span class="hl-row-plays tabular-num"
                                >{entry.plays > 0 ? `${entry.plays}×` : '—'}</span
                            >
                            <span class="hl-row-play">
                                <Play size={13} fill="currentColor" />
                            </span>
                        </button>
                    {/each}
                </div>
            {/if}
        {/if}
    </div>
</section>

<style>
    .highlights-view {
        position: relative;
        height: 100%;
        overflow-y: auto;
        padding: calc(var(--chrome-top) + 8px) clamp(20px, 4vw, 48px) 40px;
    }

    .highlights-view :global(.hl-backdrop) {
        --art-opacity: 0.32;
    }

    :global([data-theme='light']) .highlights-view :global(.hl-backdrop) {
        --art-opacity: 0.14;
    }

    .hl-scrim {
        position: absolute;
        inset: 0;
        background: linear-gradient(
            180deg,
            color-mix(in oklab, var(--bg-primary) 24%, transparent) 0%,
            color-mix(in oklab, var(--bg-primary) 62%, transparent) 46%,
            var(--bg-primary) 88%
        );
        pointer-events: none;
    }

    .hl-content {
        position: relative;
        z-index: 1;
        width: 100%;
        max-width: 1180px;
        margin: 0 auto;
        display: flex;
        flex-direction: column;
        gap: clamp(22px, 3.4vh, 34px);
    }

    .hl-hero {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 24px;
        padding-bottom: 16px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .hl-kicker {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    h1 {
        margin-top: 4px;
        font-family: var(--font-sans);
        font-size: clamp(32px, 3.8vw, 46px);
        font-weight: 700;
        letter-spacing: -0.035em;
        line-height: 1.04;
    }

    .hl-sub {
        margin-top: 6px;
        font-size: 13px;
        color: var(--text-secondary);
    }

    .hl-total {
        display: flex;
        align-items: baseline;
        gap: 10px;
        flex-shrink: 0;
        padding-bottom: 2px;
    }

    .hl-total-num {
        font-family: var(--font-display);
        font-size: clamp(36px, 4vw, 50px);
        line-height: 1;
        letter-spacing: -0.02em;
        color: var(--text-primary);
    }

    .hl-total-label {
        font-size: 9.5px;
        font-weight: 600;
        line-height: 1.35;
        letter-spacing: 0.12em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    /* Top three: large prints with the rank set into the artwork */
    .hl-featured {
        display: grid;
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: clamp(14px, 2vw, 24px);
    }

    .hl-feature {
        display: flex;
        flex-direction: column;
        gap: 11px;
        min-width: 0;
        text-align: left;
        border-radius: var(--cover-radius-md);
    }

    .hl-feature-art {
        position: relative;
        display: block;
        aspect-ratio: 1;
        border-radius: var(--cover-radius-md);
        transition: transform 300ms var(--ease-out-quart);
    }

    /* Top scrim keeps the white rank legible on light covers. */
    .hl-feature-art::before {
        content: '';
        position: absolute;
        inset: 0;
        z-index: 1;
        border-radius: inherit;
        background: linear-gradient(
            180deg,
            rgba(0, 0, 0, 0.46) 0%,
            rgba(0, 0, 0, 0.12) 26%,
            transparent 46%
        );
        pointer-events: none;
    }

    .hl-feature-art::after {
        content: '';
        position: absolute;
        inset: 0;
        border-radius: inherit;
        box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.14);
        pointer-events: none;
    }

    @media (hover: hover) {
        .hl-feature:hover .hl-feature-art {
            transform: translate3d(0, -4px, 0) scale(1.012);
        }
    }

    .hl-feature:active .hl-feature-art {
        transform: scale(0.985);
    }

    .hl-feature.on .hl-feature-art {
        box-shadow: 0 0 0 2px var(--accent-color);
    }

    .hl-feature-rank {
        position: absolute;
        left: 12px;
        top: 6px;
        z-index: 2;
        font-family: var(--font-display);
        font-style: italic;
        font-size: clamp(38px, 4.6vw, 60px);
        line-height: 1;
        letter-spacing: -0.03em;
        color: #ffffff;
        text-shadow: 0 2px 22px rgba(0, 0, 0, 0.55);
        pointer-events: none;
    }

    .hl-feature-veil {
        position: absolute;
        inset: 0;
        z-index: 1;
        display: grid;
        place-items: center;
        border-radius: inherit;
        background: rgba(0, 0, 0, 0.34);
        opacity: 0;
        transition: opacity 180ms var(--ease-out-quart);
    }

    .hl-feature:hover .hl-feature-veil,
    .hl-feature:focus-visible .hl-feature-veil {
        opacity: 1;
    }

    .hl-feature-play {
        width: 46px;
        height: 46px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: #ffffff;
        color: #0b0d10;
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
        transform: scale(0.9);
        transition: transform 220ms var(--ease-spring);
    }

    .hl-feature:hover .hl-feature-play {
        transform: scale(1);
    }

    .hl-feature-meta {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        padding: 0 2px;
    }

    .hl-feature-title {
        font-family: var(--font-sans);
        font-size: 17px;
        font-weight: 650;
        letter-spacing: -0.015em;
        color: var(--text-primary);
    }

    .hl-feature-artist {
        font-size: 13px;
        color: var(--text-secondary);
    }

    .hl-feature-plays {
        margin-top: 3px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .hl-feature.on .hl-feature-plays {
        color: var(--accent-text);
    }

    /* Ranks 04–12: a two-column editorial index with hairline rules */
    .hl-index {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        column-gap: clamp(20px, 3vw, 40px);
        align-items: start;
    }

    .hl-row {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
        padding: 8px 6px;
        border-top: 1px solid var(--border-subtle);
        border-radius: 0;
        text-align: left;
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .hl-row:hover {
        background: color-mix(in srgb, var(--text-primary) 4%, transparent);
    }

    .hl-row-rank {
        width: 28px;
        flex-shrink: 0;
        font-family: var(--font-display);
        font-style: italic;
        font-size: 17px;
        line-height: 1;
        text-align: right;
        color: var(--text-muted);
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .hl-row.on .hl-row-rank,
    .hl-row:hover .hl-row-rank {
        color: var(--accent-text);
    }

    .hl-row-meta {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 1px;
    }

    .hl-row-title {
        font-size: 13.5px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .hl-row.on .hl-row-title {
        color: var(--accent-text);
    }

    .hl-row-artist {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .hl-row-plays {
        flex-shrink: 0;
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .hl-row-play {
        display: grid;
        place-items: center;
        width: 28px;
        height: 28px;
        flex-shrink: 0;
        border-radius: 50%;
        color: var(--text-muted);
        opacity: 0;
        transform: translate3d(-3px, 0, 0);
        transition:
            opacity var(--dur-fast) var(--ease-out-quart),
            transform 200ms var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .hl-row:hover .hl-row-play,
    .hl-row:focus-visible .hl-row-play {
        opacity: 1;
        transform: none;
        color: var(--accent-text);
    }

    .hl-row:active .hl-row-play {
        color: var(--color-on-accent);
        background: var(--accent-color);
    }

    .hl-empty {
        flex: 1;
        min-height: 44vh;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 10px;
        text-align: center;
        color: var(--text-muted);
    }

    .hl-empty h2 {
        font-family: var(--font-sans);
        font-size: 22px;
        font-weight: 650;
        color: var(--text-primary);
    }

    .hl-empty p {
        font-size: 13px;
    }

    /* Entrance: hero settles, the three prints rise in order, then the index follows. */
    @keyframes hl-rise {
        from {
            opacity: 0;
            transform: translate3d(0, 18px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .hl-heading {
        animation: hl-rise 520ms var(--ease-out-quart) both;
    }

    .hl-total {
        animation: hl-rise 520ms var(--ease-out-quart) 80ms both;
    }

    .hl-feature {
        animation: hl-rise 560ms var(--ease-out-quart) both;
        animation-delay: calc(120ms + var(--i, 0) * 80ms);
    }

    .hl-row {
        animation: hl-rise 460ms var(--ease-out-quart) both;
        animation-delay: calc(300ms + var(--i, 0) * 35ms);
    }

    @media (max-width: 900px) {
        .hl-featured {
            grid-template-columns: minmax(0, 1fr);
            gap: 2px;
        }

        .hl-feature {
            flex-direction: row;
            align-items: center;
            gap: 14px;
            padding: 7px 2px;
        }

        .hl-feature-art {
            flex: 0 0 76px;
            width: 76px;
            aspect-ratio: 1;
        }

        .hl-feature-rank {
            left: 8px;
            top: 4px;
            font-size: 26px;
        }

        .hl-feature-meta {
            padding: 0;
        }

        .hl-feature-title {
            font-size: 16px;
        }

        .hl-feature-veil {
            display: none;
        }

        .hl-index {
            grid-template-columns: minmax(0, 1fr);
        }
    }

    @media (max-width: 768px) {
        .highlights-view {
            padding: 10px 16px 32px;
        }

        .hl-hero {
            align-items: flex-start;
        }

        .hl-total {
            flex-direction: column;
            align-items: flex-end;
            gap: 2px;
        }

        .hl-total-label {
            text-align: right;
        }

        .hl-kicker {
            display: none;
        }

        h1 {
            margin-top: 0;
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
        }

        .hl-total-label,
        .hl-feature-plays {
            font-size: 12px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
        }

        .hl-sub {
            font-size: 12px;
        }

        .hl-row {
            min-height: 54px;
            padding: 6px 2px;
        }

        .hl-row-play {
            display: none;
        }

        /* Shared empty-state language: left-aligned start screen, serif title. */
        .hl-empty {
            justify-content: flex-start;
            align-items: flex-start;
            min-height: 0;
            gap: 10px;
            padding: 32px 0 0;
            text-align: left;
        }

        .hl-empty h2 {
            font-family: var(--font-display);
            font-size: 22px;
            font-weight: 500;
            letter-spacing: -0.01em;
            line-height: 1.2;
        }

        .hl-empty p {
            font-size: 14px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .hl-heading,
        .hl-total,
        .hl-feature,
        .hl-row {
            animation: none;
        }

        .hl-feature:hover .hl-feature-art,
        .hl-feature:hover .hl-feature-play {
            transform: none;
        }
    }
</style>
