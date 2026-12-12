import type { LyricsLine } from '../types';

/** Index of the last line that has started, or -1 before the first one. */
export function activeLineIndex(lines: LyricsLine[], positionMs: number): number {
    let lo = 0;
    let hi = lines.length - 1;
    let found = -1;
    while (lo <= hi) {
        const mid = (lo + hi) >> 1;
        if (lines[mid].timeMs <= positionMs) {
            found = mid;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    return found;
}

export function clamp01(value: number): number {
    return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
}

/** The last line has no successor, so its sweep holds for a few seconds. */
export function lineEndMs(lines: LyricsLine[], index: number): number {
    const line = lines[index];
    if (!line) return 0;
    return lines[index + 1]?.timeMs ?? line.timeMs + 4_000;
}

/** 0..1 crossfade along a line, used as the karaoke fill for line-level lyrics. */
export function lineFill(lines: LyricsLine[], index: number, positionMs: number): number {
    const line = lines[index];
    if (!line) return 0;
    return clamp01((positionMs - line.timeMs) / Math.max(1, lineEndMs(lines, index) - line.timeMs));
}

/**
 * Per-word fill for real A2/aligner timings. Synthetic words (spread from line
 * bounds) return null so the line keeps its single smooth sweep.
 */
export function wordFills(
    line: LyricsLine,
    nextLineMs: number | undefined,
    positionMs: number,
): number[] | null {
    if (line.words.length === 0 || line.words.every((word) => word.synthetic === true)) return null;
    return line.words.map((word, index) => {
        const start = word.timeMs;
        const end =
            word.endMs ??
            line.words[index + 1]?.timeMs ??
            nextLineMs ??
            start + 600;
        const span = Math.max(1, Math.min(end - start, 4_000));
        return clamp01((positionMs - start) / span);
    });
}

/** Sliding window of lines around the active one, clamped to the list. */
export function lyricWindow(
    count: number,
    active: number,
    size = 3,
): { start: number; end: number } {
    if (count <= 0) return { start: 0, end: 0 };
    const center = active < 0 ? 0 : Math.min(active, count - 1);
    let start = Math.max(0, center - Math.floor(size / 2));
    start = Math.min(start, Math.max(0, count - size));
    return { start, end: Math.min(count, start + size) };
}
