<script lang="ts">
    import { DropdownMenu } from 'bits-ui';
    import {
        Captions,
        CloudDownload,
        Clock,
        RefreshCw,
        Sparkles,
        WandSparkles,
    } from 'lucide-svelte';
    import { mobileViewport } from '../mobile.svelte';
    import { appStore } from '../stores/app.svelte';
    import type { Track } from '../types';
    import LyricsStudio from './LyricsStudio.svelte';

    interface Props {
        track: Track;
        compact?: boolean;
    }

    let { track, compact = false }: Props = $props();

    let open = $state(false);
    let studioOpen = $state(false);
    let lyrics = $derived(appStore.lyrics);
    let hasLyrics = $derived(
        !!lyrics && (lyrics.text.trim().length > 0 || lyrics.lines.length > 0),
    );
    let hasWords = $derived(lyrics?.hasWordTiming === true);
    let busy = $derived(appStore.lyricsAligningPath === track.path);
    let canCreate = $derived(appStore.settings.localSyncPlan !== 'lite');
    let canSearch = $derived(appStore.settings.downloadLyricsOnline);
    let cancelling = $derived(appStore.lyricsAlignCancelling);

    function openStudio() {
        open = false;
        if (busy || !lyrics?.isSynced) return;
        studioOpen = true;
    }

    async function searchOnline() {
        open = false;
        if (!canSearch) {
            appStore.showToast('Activa «Descargar letras» en Ajustes para buscar en LRCLIB');
            return;
        }
        const result = await appStore.fetchLyricsForTrack(track, true);
        if (!result || (result.text.trim().length === 0 && result.lines.length === 0)) {
            appStore.showToast('LRCLIB no tiene una letra para esta canción');
            return;
        }
        // LRCLIB often has the text with only line timing (or none); align it
        // now instead of leaving the track half-synced.
        if (canCreate && !result.hasWordTiming && result.text.trim().length > 0) {
            const aligned = await appStore.syncLyricsLocally(track);
            if (aligned) {
                appStore.showToast('Letra de LRCLIB alineada a la palabra');
            } else if (appStore.lyricsAlignError) {
                appStore.showToast(appStore.lyricsAlignError, undefined, 5000);
            }
        }
    }

    async function runModel(force = false, regenerate = false) {
        open = false;
        const aligned = await appStore.syncLyricsLocally(track, force, regenerate);
        const error = appStore.lyricsAlignError;
        if (error) {
            appStore.showToast(error, undefined, 5000);
            return;
        }
        if (aligned) {
            if (force && appStore.settings.saveLyricsToLrc && !aligned.savedLrcPath) {
                appStore.showToast(
                    'Alineación rehecha solo en esta sesión: tu .lrc no se modificó',
                    undefined,
                    5000,
                );
                return;
            }
            appStore.showToast(
                aligned.createdLyrics
                    ? 'Letra creada desde el audio'
                    : force
                      ? 'Sincronización reparada'
                      : 'Letra alineada a la palabra',
            );
        }
    }

    function generate() {
        if (!canCreate) {
            open = false;
            appStore.showToast('Cambia a Turbo o Studio en Letras para crear la letra');
            return;
        }
        void runModel();
    }
</script>

<DropdownMenu.Root bind:open>
    <DropdownMenu.Trigger
        class="lyrics-menu-trigger {compact ? 'compact' : ''}"
        aria-label="Opciones de letra"
        title="Opciones de letra"
    >
        {#if busy}
            <span class="lm-spinner" aria-hidden="true"></span>
        {:else}
            <Captions size={compact ? 15 : 14} />
        {/if}
        <span>Letras</span>
    </DropdownMenu.Trigger>
    <DropdownMenu.Portal>
        <DropdownMenu.Content
            class="ciacco-menu-content lyrics-menu"
            side="bottom"
            align="end"
            sideOffset={8}
        >
            <DropdownMenu.Item
                class="ciacco-menu-item"
                disabled={busy}
                onSelect={searchOnline}
                title="Reemplaza la letra actual si LRCLIB encuentra otra"
            >
                <span class="lm-left">
                    <CloudDownload size={14} />
                    <span>Buscar letras en LRCLIB</span>
                </span>
                {#if !canSearch}
                    <span class="lm-hint">Apagado</span>
                {:else if hasLyrics}
                    <span class="lm-hint">Reemplaza</span>
                {/if}
            </DropdownMenu.Item>

            {#if hasLyrics && lyrics?.isSynced && !mobileViewport.current}
                <DropdownMenu.Item
                    class="ciacco-menu-item"
                    disabled={busy}
                    onSelect={openStudio}
                    title="Estudio de tiempos: mueve cada palabra sobre la línea de tiempo"
                >
                    <span class="lm-left">
                        <Clock size={14} />
                        <span>Corregir tiempos</span>
                    </span>
                    <span class="lm-hint">Estudio</span>
                </DropdownMenu.Item>
            {/if}

            {#if hasLyrics}
                {#if hasWords}
                    <DropdownMenu.Item
                        class="ciacco-menu-item"
                        disabled={busy}
                        onSelect={() => runModel(true)}
                        title="Reparación automática: vuelve a analizar el audio y reemplaza los tiempos guardados"
                    >
                        <span class="lm-left">
                            <RefreshCw size={14} />
                            <span>Reparar sincronización</span>
                        </span>
                    </DropdownMenu.Item>
                    {#if canCreate}
                        <DropdownMenu.Item
                            class="ciacco-menu-item"
                            disabled={busy}
                            onSelect={() => runModel(true, true)}
                            title="Ignora la letra actual y vuelve a escribirla desde el audio"
                        >
                            <span class="lm-left">
                                <Sparkles size={14} />
                                <span>Regenerar letra</span>
                            </span>
                            <span class="lm-hint">Reescribe el texto</span>
                        </DropdownMenu.Item>
                    {/if}
                {:else}
                    <DropdownMenu.Item
                        class="ciacco-menu-item"
                        disabled={busy}
                        onSelect={() => runModel()}
                        title="Descarga única del motor: ~380 MB en Lite, ~1 GB en Turbo"
                    >
                        <span class="lm-left">
                            <WandSparkles size={14} />
                            <span>Alinear a la palabra</span>
                        </span>
                    </DropdownMenu.Item>
                {/if}
            {:else}
                <DropdownMenu.Item
                    class="ciacco-menu-item"
                    disabled={busy}
                    onSelect={generate}
                    title="Whisper escribe la letra y wav2vec2 la alinea (~1 GB la primera vez; ~1.8 GB con GPU)"
                >
                    <span class="lm-left">
                        <Sparkles size={14} />
                        <span>Generar letras</span>
                    </span>
                    <span class="lm-hint">{canCreate ? 'Whisper' : 'Requiere Whisper'}</span>
                </DropdownMenu.Item>
            {/if}

            {#if busy}
                <div class="lm-status" role="status">
                    <span class="lm-spinner" aria-hidden="true"></span>
                    <span>Analizando canción…</span>
                    <button
                        type="button"
                        class="lm-cancel"
                        disabled={cancelling}
                        onclick={() => void appStore.cancelLocalAlignDownload()}
                    >
                        {cancelling ? 'Cancelando…' : 'Cancelar'}
                    </button>
                </div>
            {/if}
        </DropdownMenu.Content>
    </DropdownMenu.Portal>
</DropdownMenu.Root>

<LyricsStudio {track} bind:open={studioOpen} />

<style>
    /* bits-ui renders these elements outside the component's DOM scope. */
    :global(.lyrics-menu-trigger) {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 30px;
        padding: 0 10px;
        border-radius: 999px;
        border: 1px solid var(--border-subtle);
        background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        color: var(--text-secondary);
        font-size: 12px;
        font-weight: 600;
        white-space: nowrap;
        transition:
            color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart);
    }

    :global(.lyrics-menu-trigger:hover) {
        color: var(--text-primary);
        border-color: var(--border-strong);
        background: var(--bg-hover);
    }

    :global(.lyrics-menu-trigger.compact) {
        height: 28px;
        padding: 0 8px;
        font-size: 11.5px;
    }

    :global(.lyrics-menu) {
        min-width: 232px;
        max-width: 280px;
    }

    :global(.lyrics-menu .lm-left) {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }

    :global(.lyrics-menu .lm-hint) {
        flex-shrink: 0;
        font-size: 10.5px;
        color: var(--text-muted);
        white-space: nowrap;
    }

    :global(.lyrics-menu .ciacco-menu-item[data-disabled]) {
        opacity: 0.55;
    }

    :global(.lyrics-menu .lm-status) {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 10px 4px;
        font-size: 11.5px;
        color: var(--text-secondary);
    }

    :global(.lyrics-menu .lm-cancel) {
        margin-left: auto;
        height: 28px;
        padding: 0 10px;
        border-radius: 7px;
        border: 1px solid var(--border-subtle);
        color: var(--text-primary);
        font-size: 11.5px;
        font-weight: 600;
        white-space: nowrap;
    }

    :global(.lyrics-menu .lm-cancel:hover:not(:disabled)) {
        border-color: var(--color-danger);
        color: var(--color-danger);
    }

    :global(.lyrics-menu .lm-cancel:disabled) {
        opacity: 0.55;
    }

    :global(.lyrics-menu .lm-spinner) {
        width: 11px;
        height: 11px;
        flex-shrink: 0;
        border-radius: 50%;
        border: 2px solid currentColor;
        border-top-color: transparent;
        animation: lyrics-spin 0.8s linear infinite;
    }

    @keyframes lyrics-spin {
        to {
            transform: rotate(360deg);
        }
    }
</style>
