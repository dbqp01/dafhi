<script lang="ts">
    import { RefreshCw, Sparkles } from 'lucide-svelte';
    import { untrack } from 'svelte';
    import { analyzeTrackCmd, getTrackAnalysisCmd, isTauriRuntime } from '../api';
    import type { Track, TrackAnalysis } from '../types';

    interface Props {
        track: Track;
    }

    let { track }: Props = $props();

    let analysis = $state<TrackAnalysis | null>(null);
    let loading = $state(false);
    let failed = $state(false);
    const supported = isTauriRuntime();

    async function load(trackId: number) {
        if (!isTauriRuntime()) return;
        analysis = null;
        failed = false;
        try {
            const cached = await getTrackAnalysisCmd(trackId);
            if (track.id === trackId) analysis = cached;
        } catch {
            // No cached analysis is the normal state, not an error.
        }
    }

    $effect(() => {
        const trackId = track.id;
        untrack(() => void load(trackId));
    });

    async function analyze() {
        if (loading || !isTauriRuntime()) return;
        loading = true;
        failed = false;
        try {
            analysis = await analyzeTrackCmd(track.id);
        } catch {
            failed = true;
        } finally {
            loading = false;
        }
    }

    const detail = $derived.by(() => {
        if (!analysis) return '';
        const confidence = Math.round(analysis.moodConfidence * 100);
        const sampled = analysis.sampled ? ' · muestra parcial' : '';
        return `Ánimo estimado por DSP · confianza ${confidence}%${sampled}`;
    });
</script>

{#if supported}
    {#if analysis}
        <div class="mood-line" title={detail}>
            <Sparkles size={12} aria-hidden="true" />
            <span>Ánimo: <strong>{analysis.moodLabel}</strong></span>
            {#if analysis.bpm > 0}
                <span class="mood-dot" aria-hidden="true">·</span>
                <span class="tabular-num">{Math.round(analysis.bpm)} BPM</span>
            {/if}
            {#if analysis.key}
                <span class="mood-dot" aria-hidden="true">·</span>
                <span>{analysis.key}</span>
            {/if}
            <button
                class="mood-refresh"
                onclick={() => void analyze()}
                disabled={loading}
                title="Reanalizar ánimo"
                aria-label="Reanalizar ánimo"
            >
                <RefreshCw size={11} />
            </button>
        </div>
    {:else if loading}
        <div class="mood-line"><Sparkles size={12} aria-hidden="true" /> Analizando ánimo…</div>
    {:else}
        <button
            class="mood-line mood-action"
            onclick={() => void analyze()}
            title="Analiza la onda: tempo, tonalidad y ánimo aproximado"
        >
            <Sparkles size={12} aria-hidden="true" /> {failed ? 'Reintentar análisis' : 'Analizar ánimo'}
        </button>
    {/if}
{/if}

<style>
    .mood-line {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        width: fit-content;
        margin-top: 2px;
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-muted);
    }

    .mood-line strong {
        color: var(--text-secondary);
        font-weight: 600;
    }

    .mood-dot {
        opacity: 0.55;
    }

    .mood-refresh {
        display: grid;
        place-items: center;
        width: 20px;
        height: 20px;
        margin-left: 2px;
        padding: 0;
        border: 0;
        border-radius: 50%;
        background: transparent;
        color: var(--text-muted);
        opacity: 0.65;
        cursor: pointer;
        transition:
            opacity var(--dur-fast) ease,
            background-color var(--dur-fast) ease,
            color var(--dur-fast) ease;
    }

    .mood-refresh:hover,
    .mood-refresh:focus-visible {
        opacity: 1;
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .mood-action {
        padding: 0;
        border: 0;
        background: none;
        font: inherit;
        color: var(--text-muted);
        cursor: pointer;
        transition: color var(--dur-fast) ease;
    }

    .mood-action:hover {
        color: var(--text-secondary);
    }

    .mood-action:disabled {
        opacity: 0.6;
        cursor: default;
    }
</style>
