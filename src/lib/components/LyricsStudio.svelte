<script lang="ts">
    import { FastForward, Pause, Play, Rewind, Scissors, Trash2, X } from 'lucide-svelte';
    import { tick, untrack } from 'svelte';
    import { formatDuration } from '../api';
    import { buildStudioLrc, clampMarkerTime, type StudioLine } from '../lyrics-timing';
    import { appStore } from '../stores/app.svelte';
    import type { Track } from '../types';

    interface Props {
        track: Track;
        open?: boolean;
    }

    let { track, open = $bindable(false) }: Props = $props();

    let lines = $state<StudioLine[]>([]);
    let initialJson = '';
    let selectedLine = $state(0);
    let selectedWord = $state(-1);
    let windowStart = $state(0);
    let windowEnd = $state(4000);
    let saving = $state(false);
    let panelEl = $state<HTMLElement | null>(null);

    let currentLine = $derived(lines[selectedLine] ?? null);
    let dirty = $derived(lines.length > 0 && JSON.stringify(lines) !== initialJson);
    let positionMs = $derived(appStore.playback.positionMs);
    let spanMs = $derived(Math.max(1, windowEnd - windowStart));
    let playheadPct = $derived(((positionMs - windowStart) / spanMs) * 100);
    let selectedTime = $derived(
        selectedWord >= 0
            ? (currentLine?.words[selectedWord]?.timeMs ?? 0)
            : (currentLine?.timeMs ?? 0),
    );

    // Ruler: 100 ms ticks when the window is tight, coarser on long lines.
    let tickStep = $derived(spanMs <= 3000 ? 100 : spanMs <= 6000 ? 250 : 500);
    let labelStep = $derived(spanMs > 6000 ? 2000 : 1000);
    let ticks = $derived.by(() => {
        const out: { ms: number; left: number; label: string }[] = [];
        const first = Math.ceil(windowStart / tickStep) * tickStep;
        for (let ms = first; ms <= windowEnd; ms += tickStep) {
            out.push({
                ms,
                left: ((ms - windowStart) / spanMs) * 100,
                label: ms % labelStep === 0 ? formatMs(ms) : '',
            });
        }
        return out;
    });

    function formatMs(ms: number): string {
        const total = Math.max(0, Math.round(ms));
        const minutes = Math.floor(total / 60_000);
        const seconds = Math.floor(total / 1000) % 60;
        const centis = Math.floor((total % 1000) / 10);
        return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}.${String(centis).padStart(2, '0')}`;
    }

    function nextLineTime(index: number): number | null {
        const next = lines[index + 1];
        if (!next) return null;
        return next.words[0]?.timeMs ?? next.timeMs;
    }

    function load() {
        const lyrics = appStore.lyrics;
        lines = (lyrics?.lines ?? []).map((line) => ({
            timeMs: line.timeMs,
            text: line.text,
            words: line.words.map((word) => ({ timeMs: word.timeMs, text: word.text })),
        }));
        initialJson = JSON.stringify(lines);
        const position = appStore.playback.positionMs;
        let index = 0;
        for (let i = 0; i < lines.length; i++) {
            if (position >= lines[i].timeMs) index = i;
            else break;
        }
        selectedLine = Math.max(0, Math.min(index, lines.length - 1));
        selectedWord = lines[selectedLine]?.words.length ? 0 : -1;
        refreshWindow();
        void tick().then(() => panelEl?.focus());
    }

    function refreshWindow() {
        const line = lines[selectedLine];
        if (!line) {
            windowStart = 0;
            windowEnd = 4000;
            return;
        }
        const first = line.words[0]?.timeMs ?? line.timeMs;
        const next = nextLineTime(selectedLine);
        const last = line.words[line.words.length - 1]?.timeMs ?? line.timeMs;
        const endRef = next !== null && next > first ? next : last + 2500;
        let start = Math.max(0, first - 500);
        let end = Math.max(endRef + 250, start + 2000);
        if (end - start > 10_000) end = start + 10_000;
        windowStart = Math.round(start / 100) * 100;
        windowEnd = Math.round(end / 100) * 100;
    }

    function selectLine(index: number) {
        selectedLine = index;
        selectedWord = lines[index]?.words.length ? 0 : -1;
        refreshWindow();
    }

    function setMarkerTime(lineIndex: number, wordIndex: number, ms: number) {
        const line = lines[lineIndex];
        if (!line) return;
        const time = clampMarkerTime(lines, lineIndex, wordIndex, ms);
        if (wordIndex >= 0 && wordIndex < line.words.length) {
            line.words[wordIndex].timeMs = time;
            if (wordIndex === 0) line.timeMs = time;
        } else {
            line.timeMs = time;
        }
    }

    function nudge(delta: number) {
        setMarkerTime(selectedLine, selectedWord, selectedTime + delta);
        refreshWindow();
    }

    function markNow() {
        setMarkerTime(selectedLine, selectedWord, appStore.playback.positionMs);
        refreshWindow();
        const line = lines[selectedLine];
        if (line && selectedWord >= 0 && selectedWord + 1 < line.words.length) {
            selectedWord += 1;
        }
    }

    interface DragState {
        lineIndex: number;
        wordIndex: number;
        left: number;
        width: number;
    }

    let drag = $state<DragState | null>(null);

    function startDrag(event: PointerEvent, lineIndex: number, wordIndex: number) {
        event.preventDefault();
        event.stopPropagation();
        selectedLine = lineIndex;
        selectedWord = wordIndex;
        const track = (event.currentTarget as HTMLElement).closest('.ls-track');
        if (!(track instanceof HTMLElement)) return;
        const rect = track.getBoundingClientRect();
        drag = { lineIndex, wordIndex, left: rect.left, width: rect.width };
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    }

    function moveDrag(event: PointerEvent) {
        if (!drag || drag.width <= 0) return;
        const ratio = Math.max(0, Math.min(1, (event.clientX - drag.left) / drag.width));
        setMarkerTime(drag.lineIndex, drag.wordIndex, windowStart + ratio * spanMs);
    }

    function endDrag() {
        drag = null;
    }

    function seekFromTrack(event: MouseEvent) {
        const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const ratio = Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width));
        void appStore.seek(windowStart + ratio * spanMs);
    }

    function seekBy(deltaMs: number) {
        void appStore.seek(Math.max(0, appStore.playback.positionMs + deltaMs));
    }

    function splitWords() {
        const line = lines[selectedLine];
        if (!line || line.words.length > 0) return;
        const tokens = line.text.trim().split(/\s+/).filter(Boolean);
        if (tokens.length < 2) return;
        const next = nextLineTime(selectedLine) ?? line.timeMs + 4000;
        const span = Math.max(600, Math.min(next - line.timeMs, 8000));
        const weights = tokens.map((token) => Math.max(1, [...token].length));
        const total = weights.reduce((sum, weight) => sum + weight, 0);
        let cumulative = 0;
        line.words = tokens.map((text, index) => {
            const timeMs = line.timeMs + Math.round((span * cumulative) / total);
            cumulative += weights[index];
            return { timeMs, text };
        });
        line.text = tokens.join(' ');
        selectedWord = 0;
        refreshWindow();
    }

    function removeWord() {
        const line = lines[selectedLine];
        if (!line || selectedWord < 0) return;
        line.words.splice(selectedWord, 1);
        if (line.words.length > 0) {
            line.text = line.words.map((word) => word.text).join(' ');
            if (selectedWord === 0) line.timeMs = line.words[0].timeMs;
            selectedWord = Math.min(selectedWord, line.words.length - 1);
        } else {
            selectedWord = -1;
            line.timeMs = Math.round(line.timeMs);
        }
        refreshWindow();
    }

    async function save() {
        if (saving) return;
        const lrc = buildStudioLrc(lines);
        if (!lrc.trim()) {
            appStore.showToast('No hay líneas para guardar');
            return;
        }
        saving = true;
        const ok = await appStore.saveLyricsTiming(track, lrc);
        saving = false;
        if (ok) open = false;
    }

    function close() {
        if (saving) return;
        if (dirty && !confirm('¿Descartar los cambios de la letra?')) return;
        open = false;
    }

    $effect(() => {
        void track.path;
        if (!open) return;
        untrack(load);
    });

    // The active line follows playback only while the editor is untouched, so a
    // user placing a marker is never dragged away mid-drag.
    $effect(() => {
        if (!open || dirty || drag) return;
        const position = positionMs;
        if (position < windowStart || position > windowEnd) return;
        let index = selectedLine;
        for (let i = 0; i < lines.length; i++) {
            if (position >= (lines[i].words[0]?.timeMs ?? lines[i].timeMs)) index = i;
            else break;
        }
        if (index !== selectedLine) {
            selectedLine = index;
            selectedWord = lines[index]?.words.length ? 0 : -1;
            refreshWindow();
        }
    });
</script>

<svelte:window
    onkeydown={(event) => {
        if (!open) return;
        if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            close();
        }
    }}
/>

{#if open}
    <div class="ls-backdrop" role="presentation" onclick={close}></div>
    <div
        bind:this={panelEl}
        class="ls-panel"
        role="dialog"
        aria-modal="true"
        aria-label="Corregir tiempos de la letra"
        tabindex="-1"
    >
        <header class="ls-head">
            <div class="ls-head-text">
                <h2>Corregir letra</h2>
                <p class="truncate" title={track.title || track.fileName}>
                    {track.title || track.fileName} · {lines.length} líneas
                </p>
            </div>
            <div class="ls-head-actions">
                <button class="ls-save" disabled={saving || !dirty} onclick={() => void save()}>
                    {saving ? 'Guardando…' : 'Guardar .lrc'}
                </button>
                <button class="ls-close" aria-label="Cerrar" title="Cerrar" onclick={close}>
                    <X size={17} />
                </button>
            </div>
        </header>

        <div class="ls-body">
            <aside class="ls-lines" aria-label="Líneas de la letra">
                {#each lines as line, index (index)}
                    <button
                        class="ls-line"
                        class:selected={index === selectedLine}
                        onclick={() => selectLine(index)}
                    >
                        <span class="ls-line-time tabular-num">{formatMs(line.timeMs)}</span>
                        <span class="ls-line-text truncate">{line.text || '♪'}</span>
                        {#if line.words.length > 0}
                            <span
                                class="ls-line-words tabular-num"
                                title={`${line.words.length} palabras con tiempo propio`}
                                >{line.words.length}p</span
                            >
                        {/if}
                    </button>
                {/each}
            </aside>

            <div class="ls-editor">
                {#if !currentLine}
                    <div class="ls-empty">
                        <p>Esta canción no tiene una letra sincronizada que corregir.</p>
                    </div>
                {:else}
                    <div class="ls-transport">
                        <button
                            class="ls-icon-btn"
                            aria-label="Retroceder 3 segundos"
                            title="Retroceder 3 s"
                            onclick={() => seekBy(-3000)}
                        >
                            <Rewind size={17} />
                        </button>
                        <button
                            class="ls-play"
                            aria-label={appStore.playback.isPlaying ? 'Pausar' : 'Reproducir'}
                            onclick={() => void appStore.togglePlayPause()}
                        >
                            {#if appStore.playback.isPlaying}
                                <Pause size={19} fill="currentColor" />
                            {:else}
                                <Play size={19} fill="currentColor" />
                            {/if}
                        </button>
                        <button
                            class="ls-icon-btn"
                            aria-label="Avanzar 3 segundos"
                            title="Avanzar 3 s"
                            onclick={() => seekBy(3000)}
                        >
                            <FastForward size={17} />
                        </button>
                        <span class="ls-clock tabular-num">
                            {formatMs(positionMs)}
                            <span class="ls-clock-total">/ {formatDuration(appStore.playback.durationMs)}</span>
                        </span>
                    </div>

                    <div class="ls-ruler" aria-hidden="true">
                        {#each ticks as tick (tick.ms)}
                            <span class="ls-tick" class:major={tick.label} style="left: {tick.left}%"
                                >{#if tick.label}<span class="ls-tick-label tabular-num"
                                        >{tick.label}</span
                                    >{/if}</span
                            >
                        {/each}
                    </div>

                    <div
                        class="ls-track"
                        role="presentation"
                        onclick={seekFromTrack}
                        title="Clic para buscar en la canción"
                    >
                        {#if playheadPct >= 0 && playheadPct <= 100}
                            <span class="ls-playhead" style="left: {playheadPct}%"></span>
                        {/if}
                        {#if currentLine.words.length > 0}
                            {#each currentLine.words as word, wordIndex (wordIndex)}
                                {@const left =
                                    ((word.timeMs - windowStart) / spanMs) * 100}
                                {#if left >= -1 && left <= 101}
                                    <button
                                        class="ls-marker"
                                        class:selected={wordIndex === selectedWord}
                                        style="left: {left}%"
                                        aria-label={`${word.text}, ${formatMs(word.timeMs)}`}
                                        title={`${word.text} · ${formatMs(word.timeMs)}`}
                                        onpointerdown={(event) =>
                                            startDrag(event, selectedLine, wordIndex)}
                                        onpointermove={moveDrag}
                                        onpointerup={endDrag}
                                        onpointercancel={endDrag}
                                        onclick={(event) => event.stopPropagation()}
                                    >
                                        <span class="ls-marker-grip"></span>
                                    </button>
                                {/if}
                            {/each}
                        {:else}
                            {@const left = ((currentLine.timeMs - windowStart) / spanMs) * 100}
                            {#if left >= -1 && left <= 101}
                                <button
                                    class="ls-marker selected line"
                                    style="left: {left}%"
                                    aria-label={`Inicio de la línea, ${formatMs(currentLine.timeMs)}`}
                                    title={`Inicio de línea · ${formatMs(currentLine.timeMs)}`}
                                    onpointerdown={(event) => startDrag(event, selectedLine, -1)}
                                    onpointermove={moveDrag}
                                    onpointerup={endDrag}
                                    onpointercancel={endDrag}
                                    onclick={(event) => event.stopPropagation()}
                                >
                                    <span class="ls-marker-grip"></span>
                                </button>
                            {/if}
                        {/if}
                    </div>

                    <div class="ls-readout">
                        <div class="ls-readout-time tabular-num">{formatMs(selectedTime)}</div>
                        <div class="ls-readout-meta">
                            {#if selectedWord >= 0}
                                Palabra {selectedWord + 1} de {currentLine.words.length}
                            {:else}
                                Inicio de la línea
                            {/if}
                        </div>
                    </div>

                    <div class="ls-nudges">
                        <button class="ls-nudge" onclick={() => nudge(-100)}>−100</button>
                        <button class="ls-nudge" onclick={() => nudge(-10)}>−10</button>
                        <button class="ls-nudge" onclick={() => nudge(10)}>+10</button>
                        <button class="ls-nudge" onclick={() => nudge(100)}>+100</button>
                        <span class="ls-nudge-unit">ms</span>
                        <button class="ls-mark-now accent-transition" onclick={markNow}>
                            Marcar ahora
                        </button>
                    </div>

                    <label class="ls-field">
                        <span class="ls-field-label">
                            {selectedWord >= 0 ? 'Texto de la palabra' : 'Texto de la línea'}
                        </span>
                        {#if selectedWord >= 0}
                            <input
                                class="ls-input"
                                type="text"
                                value={currentLine.words[selectedWord]?.text ?? ''}
                                oninput={(event) => {
                                    const word = currentLine?.words[selectedWord];
                                    if (!word || !currentLine) return;
                                    word.text = event.currentTarget.value;
                                    currentLine.text = currentLine.words
                                        .map((item) => item.text)
                                        .join(' ');
                                }}
                            />
                        {:else}
                            <input class="ls-input" type="text" bind:value={currentLine.text} />
                        {/if}
                    </label>

                    <div class="ls-actions">
                        {#if currentLine.words.length === 0}
                            <button
                                class="ls-action"
                                title="Reparte la línea en palabras para ajustarlas una a una"
                                onclick={splitWords}
                            >
                                <Scissors size={14} />
                                <span>Dividir en palabras</span>
                            </button>
                        {:else if selectedWord >= 0}
                            <button class="ls-action danger" onclick={removeWord}>
                                <Trash2 size={14} />
                                <span>Quitar palabra</span>
                            </button>
                        {/if}
                        <span class="ls-hint">
                            Los finales de palabra se recalculan al guardar; tu .lrc actual se
                            copia a .bak.
                        </span>
                    </div>
                {/if}
            </div>
        </div>
    </div>
{/if}

<style>
    .ls-backdrop {
        position: fixed;
        inset: 0;
        z-index: 200;
        background: rgba(0, 0, 0, 0.66);
        backdrop-filter: blur(3px);
    }

    .ls-panel {
        position: fixed;
        z-index: 201;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        width: min(1040px, 94vw);
        height: min(760px, 86vh);
        display: flex;
        flex-direction: column;
        overflow: hidden;
        background: var(--bg-elevated);
        border: 1px solid var(--border-strong);
        border-radius: 16px;
        box-shadow: var(--shadow-lg);
        outline: none;
    }

    .ls-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 16px;
        padding: 16px 18px;
        border-bottom: 1px solid var(--border-subtle);
        flex-shrink: 0;
    }

    .ls-head-text {
        min-width: 0;
    }

    .ls-head h2 {
        font-size: 17px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    .ls-head p {
        margin-top: 2px;
        font-size: 12px;
        color: var(--text-muted);
    }

    .ls-head-actions {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-shrink: 0;
    }

    .ls-save {
        height: 34px;
        padding: 0 14px;
        border-radius: 8px;
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 12.5px;
        font-weight: 600;
    }

    .ls-save:disabled {
        opacity: 0.45;
        cursor: default;
    }

    .ls-close {
        width: 34px;
        height: 34px;
        display: grid;
        place-items: center;
        border-radius: 8px;
        color: var(--text-secondary);
    }

    .ls-close:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ls-body {
        flex: 1;
        min-height: 0;
        display: grid;
        grid-template-columns: 300px minmax(0, 1fr);
    }

    .ls-lines {
        min-height: 0;
        overflow-y: auto;
        border-right: 1px solid var(--border-subtle);
        padding: 6px;
        scrollbar-width: thin;
    }

    .ls-line {
        width: 100%;
        display: flex;
        align-items: baseline;
        gap: 8px;
        padding: 8px 9px;
        border-radius: 7px;
        text-align: left;
        color: var(--text-secondary);
        font-size: 12.5px;
    }

    .ls-line:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ls-line.selected {
        background: var(--accent-color-subtle);
        color: var(--text-primary);
    }

    .ls-line-time {
        flex-shrink: 0;
        font-size: 11px;
        color: var(--text-muted);
    }

    .ls-line.selected .ls-line-time {
        color: var(--accent-text);
    }

    .ls-line-text {
        flex: 1;
        min-width: 0;
    }

    .ls-line-words {
        flex-shrink: 0;
        font-size: 10px;
        color: var(--text-muted);
    }

    .ls-editor {
        min-width: 0;
        min-height: 0;
        overflow-y: auto;
        padding: 18px 22px 22px;
        display: flex;
        flex-direction: column;
        gap: 14px;
    }

    .ls-transport {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .ls-icon-btn {
        width: 34px;
        height: 34px;
        display: grid;
        place-items: center;
        border-radius: 8px;
        color: var(--text-secondary);
    }

    .ls-icon-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ls-play {
        width: 38px;
        height: 38px;
        display: grid;
        place-items: center;
        border-radius: 50%;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ls-clock {
        margin-left: 6px;
        font-size: 13px;
        color: var(--text-primary);
    }

    .ls-clock-total {
        color: var(--text-muted);
        font-size: 11.5px;
    }

    .ls-ruler {
        position: relative;
        height: 22px;
        margin-bottom: -6px;
    }

    .ls-tick {
        position: absolute;
        bottom: 0;
        width: 1px;
        height: 5px;
        background: var(--border-strong);
    }

    .ls-tick.major {
        height: 9px;
    }

    .ls-tick-label {
        position: absolute;
        bottom: 11px;
        left: 0;
        transform: translateX(-50%);
        font-size: 10px;
        color: var(--text-muted);
        white-space: nowrap;
    }

    .ls-track {
        position: relative;
        height: 96px;
        border-radius: 10px;
        border: 1px solid var(--border-subtle);
        background: linear-gradient(
            to bottom,
            color-mix(in srgb, var(--bg-primary) 60%, transparent),
            var(--bg-primary)
        );
        cursor: crosshair;
        touch-action: none;
        overflow: hidden;
    }

    .ls-playhead {
        position: absolute;
        top: 0;
        bottom: 0;
        width: 2px;
        background: var(--accent-color);
        box-shadow: 0 0 0 1px color-mix(in srgb, var(--bg-primary) 60%, transparent);
        pointer-events: none;
        z-index: 2;
    }

    .ls-playhead::before {
        content: '';
        position: absolute;
        top: 0;
        left: -3px;
        border-left: 4px solid transparent;
        border-right: 4px solid transparent;
        border-top: 6px solid var(--accent-color);
    }

    .ls-marker {
        z-index: 1;
        position: absolute;
        top: 0;
        bottom: 0;
        width: 20px;
        margin-left: -10px;
        display: flex;
        justify-content: center;
        cursor: ew-resize;
        touch-action: none;
        background: transparent;
    }

    .ls-marker::before {
        content: '';
        position: absolute;
        top: 12px;
        bottom: 10px;
        width: 1px;
        background: color-mix(in srgb, var(--text-primary) 42%, transparent);
    }

    .ls-marker-grip {
        position: absolute;
        top: 5px;
        width: 9px;
        height: 9px;
        border-radius: 2px;
        background: var(--text-secondary);
        transform: rotate(45deg);
        transition:
            background-color 120ms ease,
            transform 120ms ease;
    }

    .ls-marker:hover .ls-marker-grip,
    .ls-marker.selected .ls-marker-grip {
        background: var(--accent-color);
        transform: rotate(45deg) scale(1.25);
    }

    .ls-marker.selected {
        z-index: 3;
    }

    .ls-marker.selected::before {
        width: 2px;
        background: var(--accent-color);
    }

    .ls-marker.line .ls-marker-grip {
        border-radius: 50%;
        transform: none;
    }

    .ls-marker.line.selected .ls-marker-grip {
        transform: scale(1.25);
    }

    .ls-readout {
        display: flex;
        align-items: baseline;
        gap: 10px;
    }

    .ls-readout-time {
        font-size: 26px;
        font-weight: 600;
        letter-spacing: -0.02em;
        color: var(--text-primary);
    }

    .ls-readout-meta {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ls-nudges {
        display: flex;
        align-items: center;
        gap: 6px;
        flex-wrap: wrap;
    }

    .ls-nudge {
        min-width: 52px;
        height: 34px;
        padding: 0 8px;
        border-radius: 8px;
        border: 1px solid var(--border-subtle);
        background: var(--bg-primary);
        font-size: 12px;
        font-variant-numeric: tabular-nums;
        color: var(--text-secondary);
    }

    .ls-nudge:hover {
        border-color: var(--border-strong);
        color: var(--text-primary);
    }

    .ls-nudge-unit {
        font-size: 11px;
        color: var(--text-muted);
    }

    .ls-mark-now {
        margin-left: auto;
        height: 34px;
        padding: 0 14px;
        border-radius: 8px;
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 12.5px;
        font-weight: 600;
    }

    .ls-field {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .ls-field-label {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ls-input {
        width: 100%;
        height: 38px;
        padding: 0 11px;
        border-radius: 8px;
        border: 1px solid var(--border-subtle);
        background: var(--bg-primary);
        color: var(--text-primary);
        font-size: 13.5px;
        outline: none;
    }

    .ls-input:focus {
        border-color: var(--accent-text);
    }

    .ls-actions {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
        margin-top: 2px;
    }

    .ls-action {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 30px;
        padding: 0 10px;
        border-radius: 7px;
        border: 1px solid var(--border-subtle);
        color: var(--text-secondary);
        font-size: 12px;
    }

    .ls-action:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ls-action.danger:hover {
        color: var(--color-danger);
        border-color: var(--color-danger);
    }

    .ls-hint {
        flex: 1;
        min-width: 200px;
        font-size: 11px;
        line-height: 1.5;
        color: var(--text-muted);
    }

    .ls-empty {
        flex: 1;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
        font-size: 13px;
        text-align: center;
    }

    @media (max-width: 768px) {
        .ls-panel {
            width: 100%;
            height: 100%;
            border-radius: 0;
            border: none;
        }

        .ls-body {
            grid-template-columns: minmax(0, 1fr);
        }

        .ls-lines {
            display: none;
        }

        .ls-editor {
            padding: 14px 16px calc(16px + var(--safe-bottom));
        }

        .ls-nudge,
        .ls-mark-now,
        .ls-icon-btn {
            height: 44px;
        }
    }
</style>
