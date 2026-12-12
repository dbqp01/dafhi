<script lang="ts">
    import { RefreshCw } from 'lucide-svelte';
    import { onMount, untrack } from 'svelte';
    import { MediaQuery } from 'svelte/reactivity';
    import { appStore } from '../stores/app.svelte';
    import type { LyricsLine, LyricsResult } from '../types';

    interface Props {
        lyrics: LyricsResult | null;
        loading: boolean;
        positionMs: number;
        isPlaying?: boolean;
        levelLow?: number;
        /** Where the lyric came from and how it was timed, shown bottom-right. */
        sourceLabel?: string;
        sourceTitle?: string;
        onSeek: (positionMs: number) => void;
        onRefresh: () => void;
    }

    let {
        lyrics,
        loading,
        positionMs,
        isPlaying = false,
        levelLow = 0,
        sourceLabel = '',
        sourceTitle = '',
        onSeek,
        onRefresh,
    }: Props = $props();

    // One persistent clock: rAF predicts the position between backend samples and
    // each sample nudges the anchor instead of restarting it (no 55 ms micro-steps).
    let smoothPositionMs = $state(untrack(() => positionMs));
    let clockAnchorMs = untrack(() => positionMs);
    let clockAnchorAt = 0;
    let pageHidden = $state(
        typeof document !== 'undefined' ? document.visibilityState === 'hidden' : false,
    );

    $effect(() => {
        if (typeof document === 'undefined') return;
        const onVis = () => {
            pageHidden = document.visibilityState === 'hidden';
        };
        document.addEventListener('visibilitychange', onVis);
        return () => document.removeEventListener('visibilitychange', onVis);
    });

    $effect(() => {
        const playing = isPlaying;
        const hidden = pageHidden;
        // Plain or missing lyrics render no clock consumer: skip the 30 fps loop.
        const synced = Boolean(lyrics?.isSynced && lyrics.lines.length > 0);
        if (!playing || hidden || !synced) {
            clockAnchorMs = positionMs;
            clockAnchorAt = performance.now();
            smoothPositionMs = positionMs;
            return;
        }
        if (clockAnchorAt === 0) {
            clockAnchorMs = positionMs;
            clockAnchorAt = performance.now();
        }
        // 30 fps is enough for a lyric sweep and halves the reactive updates.
        const frameInterval = 1000 / 30;
        let lastUpdate = 0;
        let frame = requestAnimationFrame(function tick(now) {
            if (now - lastUpdate >= frameInterval) {
                lastUpdate = now;
                const predicted = clockAnchorMs + (now - clockAnchorAt);
                if (predicted >= untrack(() => smoothPositionMs)) {
                    smoothPositionMs = predicted;
                }
            }
            frame = requestAnimationFrame(tick);
        });
        return () => cancelAnimationFrame(frame);
    });

    $effect(() => {
        const sample = positionMs;
        if (!isPlaying) return;
        const now = performance.now();
        const predicted = clockAnchorMs + (now - clockAnchorAt);
        const error = sample - predicted;
        if (Math.abs(error) > 400) {
            // Seek, track change or resume: snap instead of easing.
            clockAnchorMs = sample;
            smoothPositionMs = sample;
        } else {
            clockAnchorMs = predicted + error * 0.12;
        }
        clockAnchorAt = now;
        // rAF smooths while the window paints, but samples still advance the clock
        // when frames are throttled (occluded window, background, limited WebView).
        if (clockAnchorMs >= untrack(() => smoothPositionMs)) {
            smoothPositionMs = clockAnchorMs;
        }
    });

    let scrollContainer = $state<HTMLDivElement | null>(null);
    let manualScrollPaused = $state(false);
    const reducedMotionQuery = new MediaQuery('(prefers-reduced-motion: reduce)');
    let reducedMotion = $derived(reducedMotionQuery.current);
    let bassEnergy = $derived(
        reducedMotion ? 0 : Math.max(0, Math.min(1, Number.isFinite(levelLow) ? levelLow * 2.2 : 0)),
    );
    let manualResumeTimer: ReturnType<typeof setTimeout> | null = null;
    let lastAutoScrolledIndex = -1;

    let activeLineIndex = $derived.by(() => {
        if (!lyrics || !lyrics.isSynced || lyrics.lines.length === 0) return -1;
        const lines = lyrics.lines;
        let active = -1;
        for (let i = 0; i < lines.length; i++) {
            if (smoothPositionMs >= lines[i].timeMs) {
                active = i;
            } else {
                break;
            }
        }
        return active;
    });

    let activeWordIndex = $derived.by(() => {
        const lineIdx = activeLineIndex;
        if (!lyrics || lineIdx < 0) return -1;
        const words = lineWords[lineIdx] ?? [];
        let active = -1;
        for (let i = 0; i < words.length; i++) {
            if (smoothPositionMs >= words[i].timeMs) {
                active = i;
            } else {
                break;
            }
        }
        return active;
    });

    let activeWordProgress = $derived.by(() => {
        const lineIdx = activeLineIndex;
        const wordIdx = activeWordIndex;
        if (!lyrics || lineIdx < 0 || wordIdx < 0) return 0;
        const words = lineWords[lineIdx] ?? [];
        const word = words[wordIdx];
        const start = word.timeMs;
        // Real word ends (wav2vec2/Whisper) hold a sustained vowel for its full
        // length. Synthetic line-level timings keep the old cap so a long
        // instrumental tail never crawls.
        const nextWord = wordIdx + 1 < words.length ? words[wordIdx + 1].timeMs : undefined;
        const nextLine = lyrics.lines[lineIdx + 1]?.timeMs;
        const fallbackEnd = nextWord ?? Math.min(nextLine ?? start + 600, start + 600);
        const end = word.endMs ?? fallbackEnd;
        const maxSpan = word.synthetic ? 600 : 4_000;
        const span = Math.max(1, Math.min(end - start, maxSpan));
        return Math.min(1, Math.max(0, (smoothPositionMs - start) / span));
    });

    // CJK has no spaces between characters; keep Latin spacing, drop it for CJK
    // and before closing punctuation.
    const CJK_CHAR = /[⺀-鿿豈-﫿︰-﹏＀-￯]/;
    const CLOSING_PUNCT = /^[,.;:!?%)\]}>»”’…、。，！？」』】]/;

    function wordGap(previous: string, next: string): string {
        if (!previous || !next) return '';
        const last = previous[previous.length - 1];
        if (CJK_CHAR.test(last) || CJK_CHAR.test(next[0]) || CLOSING_PUNCT.test(next)) {
            return '';
        }
        return ' ';
    }

    interface DisplayWord {
        timeMs: number;
        endMs: number | null;
        text: string;
        synthetic: boolean;
    }

    /** Split a line like the Rust parser: spacing scripts by word, Han/Kana per char. */
    function tokenizeLine(text: string): string[] {
        const tokens: string[] = [];
        let current = '';
        for (const char of text) {
            if (/\s/.test(char)) {
                if (current) tokens.push(current);
                current = '';
            } else if (CJK_CHAR.test(char)) {
                if (current) tokens.push(current);
                current = '';
                tokens.push(char);
            } else if (/[　-〿！-･]/.test(char)) {
                if (tokens.length > 0) tokens[tokens.length - 1] += char;
                else current += char;
            } else {
                current += char;
            }
        }
        if (current) tokens.push(current);
        return tokens;
    }

    /**
     * Words to render for a line. A2 lyrics carry real timings; plain line-level
     * lyrics get deterministic weights across the line span, so karaoke still
     * follows the voice (approximate but smooth) even without a Rust rebuild.
     */
    function displayWords(line: LyricsLine, lineIndex: number): DisplayWord[] {
        const heuristic = appStore.settings.karaokeHeuristic;
        if (line.words.length > 0) {
            // A line whose words were spread from line bounds is the heuristic;
            // real A2/aligner timings still light up when the option is off.
            if (!heuristic && line.words.every((word) => word.synthetic === true)) return [];
            return line.words.map((word) => ({
                timeMs: word.timeMs,
                endMs: word.endMs,
                text: word.text,
                synthetic: word.synthetic === true,
            }));
        }
        if (!heuristic || !lyrics) return [];
        const tokens = tokenizeLine(line.text);
        if (tokens.length < 2) return [];
        const start = line.timeMs;
        const next = lyrics.lines[lineIndex + 1]?.timeMs ?? start + 4_000;
        const span = Math.min(Math.max(0, next - start), 10_000);
        if (span <= 0) return [];
        const weights = tokens.map((token) => Math.max(1, [...token].length));
        const total = weights.reduce((sum, weight) => sum + weight, 0);
        const times: number[] = [];
        let cumulative = 0;
        for (const weight of weights) {
            times.push(
                Math.min(start + Math.floor((span * cumulative) / total), start + span - 1),
            );
            cumulative += weight;
        }
        return tokens.map((text, index) => ({
            timeMs: times[index],
            endMs: times[index + 1] ?? start + span,
            text,
            synthetic: true,
        }));
    }

    // Computed once per lyrics change, never per animation frame.
    let lineWords = $derived.by<DisplayWord[][]>(() =>
        lyrics ? lyrics.lines.map((line, index) => displayWords(line, index)) : [],
    );

    // Per-letter bob: vertical only. Scaling each letter made the word visibly
    // re-settle as the wave moved through it, which read as a glitch.
    function buildCharSpring(): Keyframe[] {
        const frames: Keyframe[] = [];
        const total = 0.48;
        const dt = 1 / 120;
        let y = 0;
        let velocity = -50;
        const stiffness = 150;
        const damping = 16;
        for (let time = 0; time <= total + dt / 2; time += dt) {
            frames.push({
                transform: `translateY(${y.toFixed(2)}px)`,
                offset: Math.min(1, time / total),
            });
            velocity += (-stiffness * y - damping * velocity) * dt;
            y += velocity * dt;
        }
        frames.push({ transform: 'translateY(0)', offset: 1 });
        return frames;
    }

    const CHAR_SPRING = buildCharSpring();
    let charAnimations: Animation[] = [];

    function cancelCharAnimations() {
        for (const animation of charAnimations) animation.cancel();
        charAnimations = [];
    }

    // Starts one short vertical wave per word, letter by letter, when the word
    // becomes current. A seek mid-word skips the wave; a normal word boundary
    // starts it on time.
    $effect(() => {
        const lineIdx = activeLineIndex;
        const wordIdx = activeWordIndex;
        const playing = isPlaying;
        const rm = reducedMotion;
        const container = scrollContainer;
        charAnimations = charAnimations.filter((animation) => animation.playState === 'running');
        if (!playing || rm || lineIdx < 0 || wordIdx < 0 || !container) {
            cancelCharAnimations();
            return;
        }
        const word = lineWords[lineIdx]?.[wordIdx];
        if (!word) return;
        const next =
            lineWords[lineIdx]?.[wordIdx + 1]?.timeMs ?? lyrics?.lines[lineIdx + 1]?.timeMs;
        const current = untrack(() => smoothPositionMs);
        const delta = current - word.timeMs;
        if (delta > 160) {
            cancelCharAnimations();
            return;
        }
        if (delta < -120) return;
        const span = Math.min(600, Math.max(1, (next ?? word.timeMs + 600) - word.timeMs));
        if (span < 140) return;
        const wordEl = container.querySelector<HTMLElement>(
            `[data-line-index="${lineIdx}"] [data-word-index="${wordIdx}"]`,
        );
        const chars = wordEl?.querySelectorAll<HTMLElement>('.word-lit .char');
        if (!chars?.length) return;
        const step = span / chars.length;
        chars.forEach((charEl, index) => {
            charEl.getAnimations().forEach((animation) => animation.cancel());
            const animation = charEl.animate(CHAR_SPRING, {
                duration: 480,
                delay: Math.max(-470, index * step - delta),
                easing: 'linear',
            });
            charAnimations.push(animation);
        });
    });

    function wordEdgeStyle(): string {
        const percent = activeWordProgress * 100;
        return `--word-edge: calc(${percent.toFixed(1)}% + ${((activeWordProgress * 2 - 1) * 8).toFixed(1)}px)`;
    }

    onMount(() => () => {
        if (manualResumeTimer) clearTimeout(manualResumeTimer);
        cancelCharAnimations();
    });

    function pauseAutoScrollFor3s() {
        manualScrollPaused = true;
        if (manualResumeTimer) clearTimeout(manualResumeTimer);
        manualResumeTimer = setTimeout(() => {
            manualScrollPaused = false;
            lastAutoScrolledIndex = -1;
        }, 3000);
    }

    let hasPositioned = false;

    $effect(() => {
        const idx = activeLineIndex;
        const paused = manualScrollPaused;
        const container = scrollContainer;

        if (!container || paused || idx < 0 || idx === lastAutoScrolledIndex) return;

        const el = container.querySelector<HTMLButtonElement>(`[data-line-index="${idx}"]`);
        if (!el) return;

        lastAutoScrolledIndex = idx;
        // No top spacer: early lines clamp at 0 and sit at the top; later ones settle in the centre.
        const targetTop = el.offsetTop - container.clientHeight / 2 + el.clientHeight / 2;
        // The first positioning after opening mid-song must not animate a long scroll.
        const instant = !hasPositioned || reducedMotion;
        hasPositioned = true;
        container.scrollTo({
            top: Math.max(0, targetTop),
            behavior: instant ? 'auto' : 'smooth',
        });
    });

    $effect(() => {
        void lyrics;
        lastAutoScrolledIndex = -1;
        hasPositioned = false;
    });

    // Re-centre on rotation/resize without waiting for the next line change.
    $effect(() => {
        const container = scrollContainer;
        if (!container) return;
        const observer = new ResizeObserver(() => {
            const idx = activeLineIndex;
            if (idx < 0) return;
            const el = container.querySelector<HTMLButtonElement>(
                `[data-line-index="${idx}"]`,
            );
            if (!el) return;
            const targetTop = el.offsetTop - container.clientHeight / 2 + el.clientHeight / 2;
            container.scrollTop = Math.max(0, targetTop);
        });
        observer.observe(container);
        return () => observer.disconnect();
    });
</script>

<div class="lyrics-root">
    {#if loading}
        <div class="state-box">
            <div class="spinner"></div>
            <p>Buscando la letra…</p>
        </div>
    {:else if lyrics && lyrics.isSynced && lyrics.lines.length > 0}
        <div class="lyrics-stage">
            <div
                bind:this={scrollContainer}
                class="synced-viewport"
                role="region"
                aria-label="Letra alineada"
                onwheel={pauseAutoScrollFor3s}
                ontouchstart={pauseAutoScrollFor3s}
                onpointerdown={pauseAutoScrollFor3s}
            >
            {#each lyrics.lines as line, i (`${line.timeMs}-${i}`)}
                {@const isActive = i === activeLineIndex}
                {@const isPast = activeLineIndex >= 0 && i < activeLineIndex}
                {@const isNear = !isActive && Math.abs(i - activeLineIndex) === 1}
                {@const words = lineWords[i] ?? []}
                <!-- The active line and its neighbours keep per-letter spans so a
                     line never changes its metrics when it becomes current. -->
                {@const detailed = Math.abs(i - activeLineIndex) <= 2}
                <button
                    data-line-index={i}
                    class="lyric-line"
                    class:active={isActive}
                    class:past={isPast}
                    class:near={isNear}
                    aria-current={isActive ? 'true' : undefined}
                    dir="auto"
                    onclick={(event) => {
                        manualScrollPaused = false;
                        if (manualResumeTimer) clearTimeout(manualResumeTimer);
                        // Clicking a word seeks to that word; the rest of the line
                        // still seeks to the line start.
                        const wordEl = (event.target as HTMLElement | null)?.closest('[data-word-ms]');
                        const wordMs =
                            wordEl instanceof HTMLElement ? Number(wordEl.dataset.wordMs) : NaN;
                        onSeek(Number.isFinite(wordMs) ? wordMs : line.timeMs);
                    }}
                >
                    {#if words.length > 0}
                        {#each words as word, wi}
                            {#if detailed}
                                {@const isCurrentWord = isActive && wi === activeWordIndex}
                                <span
                                    class="word"
                                    class:word-past={isActive && wi < activeWordIndex}
                                    class:word-current={isCurrentWord}
                                    data-word-index={wi}
                                    data-word-ms={word.synthetic ? undefined : word.timeMs}
                                ><span class="word-base"
                                        >{#each [...word.text] as char, ci (ci)}<span
                                                    class="char">{char}</span
                                                >{/each}</span
                                    ><span
                                        class="word-lit"
                                        aria-hidden="true"
                                        style={isCurrentWord ? wordEdgeStyle() : undefined}
                                        >{#each [...word.text] as char, ci (ci)}<span
                                                    class="char">{char}</span
                                                >{/each}</span
                                    ></span>{wordGap(word.text, words[wi + 1]?.text ?? '')}
                            {:else}
                                <span
                                    class="word word-simple"
                                    data-word-index={wi}
                                    data-word-ms={word.synthetic ? undefined : word.timeMs}
                                >{word.text}</span>{wordGap(word.text, words[wi + 1]?.text ?? '')}
                            {/if}
                        {/each}
                    {:else}
                        {line.text || '♪'}
                    {/if}
                </button>
            {/each}
                <div class="lyrics-spacer"></div>
            </div>
        </div>
        {#if manualScrollPaused}
            <div class="pause-pill">Desplazamiento automático en pausa</div>
        {/if}
    {:else if lyrics && lyrics.text.trim().length > 0}
        <div class="unsynced-viewport">
            <pre class="plain-lyrics">{lyrics.text}</pre>
        </div>
    {:else}
        <div class="state-box">
            <p>No encontramos la letra de esta canción.</p>
            <button class="retry-btn" onclick={onRefresh}>
                <RefreshCw size={14} />
                <span>Buscar de nuevo</span>
            </button>
        </div>
    {/if}
    {#if sourceLabel && lyrics && (lyrics.lines.length > 0 || lyrics.text.trim().length > 0)}
        <div class="lyrics-source" title={sourceTitle || sourceLabel}>{sourceLabel}</div>
    {/if}
</div>

<style>
    .lyrics-root {
        display: flex;
        flex-direction: column;
        height: 100%;
        width: 100%;
        position: relative;
        overflow: hidden;
    }

    .lyrics-stage {
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
        /* Mask the wrapper, not the scroller: a mask on the scroll container
           forces a full re-raster on every scroll tick. */
        -webkit-mask-image: linear-gradient(
            to bottom,
            transparent 0,
            #000000 24px,
            #000000 70%,
            rgba(0, 0, 0, 0.9) 86%,
            transparent 100%
        );
        mask-image: linear-gradient(
            to bottom,
            transparent 0,
            #000000 24px,
            #000000 70%,
            rgba(0, 0, 0, 0.9) 86%,
            transparent 100%
        );
    }

    .synced-viewport {
        flex: 1;
        min-height: 0;
        position: relative;
        overflow-y: auto;
        animation: lyrics-stage-in 300ms var(--ease-out-quart) both;
        padding: 24px 24px 0;
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 16px;
        scrollbar-width: none;
    }

    .synced-viewport::-webkit-scrollbar {
        display: none;
    }

    /* Bottom only: lets the last lines rise to the centre. */
    .lyrics-spacer {
        height: 50%;
        flex-shrink: 0;
    }

    .lyric-line {
        width: 100%;
        text-align: left;
        font-size: 24px;
        font-weight: 500;
        line-height: 1.34;
        letter-spacing: -0.02em;
        color: var(--text-primary);
        padding: 4px 0;
        opacity: 0.38;
        transform-origin: left center;
        transform: scale(1);
        transition:
            opacity 360ms cubic-bezier(0.22, 1, 0.36, 1),
            transform 380ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    .lyric-line:dir(rtl) {
        transform-origin: right center;
    }

    .lyric-line.near {
        opacity: 0.56;
    }

    .lyric-line:hover {
        opacity: 0.78;
    }

    .lyric-line.past {
        opacity: 0.3;
    }

    .lyric-line.past.near {
        opacity: 0.44;
    }

    .lyric-line.active {
        opacity: 1;
        color: var(--text-primary);
        transform: scale(1.015);
    }

    .word {
        position: relative;
        display: inline-block;
        color: inherit;
        transition: color 220ms ease;
    }

    .char {
        display: inline-block;
    }

    /* The base word is dimmed on the active line; the bright copy on top is
       revealed from left to right as the word is sung. Past lines keep the
       full bright copy, so a line never loses its ink when it stops being
       current — that was the white-to-gray flash. */
    .word-lit {
        position: absolute;
        inset: 0;
        /* Karaoke ink: the theme's brightest ink — white on dark grounds, near-black
           on light ones. Competing with the ground always wins; a cover tint can
           merge with the bloom behind the lyrics, and white on white does not read. */
        color: var(--text-primary);
        pointer-events: none;
        opacity: 0;
        transition: opacity 220ms ease;
        --word-edge: calc(0% - 8px);
        -webkit-mask-image: linear-gradient(
            90deg,
            #000000 calc(var(--word-edge) - 8px),
            transparent calc(var(--word-edge) + 8px)
        );
        mask-image: linear-gradient(
            90deg,
            #000000 calc(var(--word-edge) - 8px),
            transparent calc(var(--word-edge) + 8px)
        );
    }

    .lyric-line.active .word {
        color: color-mix(in oklab, var(--text-primary) 56%, var(--bg-primary));
    }

    .lyric-line.active .word-lit {
        opacity: 1;
    }

    .lyric-line.active .word-past .word-lit {
        --word-edge: calc(100% + 8px);
    }

    .lyric-line.past .word-lit {
        opacity: 1;
        -webkit-mask-image: none;
        mask-image: none;
    }

    .lyric-line.past .word-simple {
        color: var(--text-primary);
    }

    .lyric-line:dir(rtl) .word-lit {
        -webkit-mask-image: linear-gradient(
            270deg,
            #000000 calc(var(--word-edge) - 8px),
            transparent calc(var(--word-edge) + 8px)
        );
        mask-image: linear-gradient(
            270deg,
            #000000 calc(var(--word-edge) - 8px),
            transparent calc(var(--word-edge) + 8px)
        );
    }

    @media (prefers-reduced-motion: reduce) {
        .synced-viewport,
        .unsynced-viewport {
            animation: none;
        }

        .lyric-line.active .word-lit {
            opacity: 0;
            -webkit-mask-image: none;
            mask-image: none;
        }

        .lyric-line.active .word-current .word-lit,
        .lyric-line.active .word-past .word-lit {
            opacity: 1;
        }
    }

    .unsynced-viewport {
        flex: 1;
        min-height: 0;
        overflow-y: auto;
        padding: 20px 24px 40px;
        animation: lyrics-stage-in 300ms var(--ease-out-quart) both;
        -webkit-mask-image: linear-gradient(
            to bottom,
            transparent 0,
            #000000 20px,
            #000000 84%,
            transparent 100%
        );
        mask-image: linear-gradient(
            to bottom,
            transparent 0,
            #000000 20px,
            #000000 84%,
            transparent 100%
        );
    }

    @keyframes lyrics-stage-in {
        from {
            opacity: 0;
            transform: translateY(6px);
        }
    }

    .plain-lyrics {
        white-space: pre-wrap;
        font-family: inherit;
        font-size: 17px;
        line-height: 1.8;
        color: var(--text-primary);
    }

    .lyrics-source {
        position: absolute;
        right: 16px;
        bottom: 8px;
        max-width: 72%;
        padding: 2px 7px;
        border-radius: 5px;
        background: color-mix(in srgb, var(--bg-primary) 62%, transparent);
        color: var(--text-secondary);
        font-size: 11px;
        line-height: 1.5;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        pointer-events: none;
    }

    .pause-pill {
        position: absolute;
        bottom: 12px;
        right: 20px;
        padding: 5px 10px;
        border-radius: 8px;
        background: var(--accent-color-muted);
        color: var(--accent-text);
        font-size: 11.5px;
        font-weight: 600;
    }

    .state-box {
        flex: 1;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 12px;
        color: var(--text-secondary);
    }

    .retry-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 7px 14px;
        border-radius: var(--radius-sm);
        background: var(--bg-hover);
        border: 1px solid var(--border-subtle);
        color: var(--text-primary);
        font-size: 12.5px;
    }

    .retry-btn:hover {
        border-color: var(--accent-text);
    }

    .spinner {
        width: 24px;
        height: 24px;
        border-radius: 50%;
        border: 2px solid var(--border-strong);
        border-top-color: var(--accent-text);
        animation: spin 0.8s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    @media (max-width: 768px) {
        .synced-viewport {
            padding: 24px 18px 0;
            gap: 14px;
        }

        .lyric-line {
            font-size: 20px;
            line-height: 1.38;
        }

        .unsynced-viewport {
            padding: 12px 18px 28px;
        }

        .plain-lyrics {
            font-size: 15.5px;
        }

        .lyrics-source {
            right: 12px;
            bottom: 6px;
            font-size: 10.5px;
        }
    }
</style>
