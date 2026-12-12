export interface StudioWord {
    timeMs: number;
    text: string;
}

export interface StudioLine {
    timeMs: number;
    text: string;
    words: StudioWord[];
}

export function snapMs(ms: number): number {
    return Math.round(ms / 10) * 10;
}

export function lrcTimestamp(ms: number): string {
    const centis = Math.round(ms / 10);
    const minutes = Math.floor(centis / 6000);
    const seconds = Math.floor(centis / 100) % 60;
    return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}.${String(centis % 100).padStart(2, '0')}`;
}

function previousLineEnd(lines: StudioLine[], index: number): number {
    const previous = lines[index - 1];
    if (!previous) return 0;
    return previous.words[previous.words.length - 1]?.timeMs ?? previous.timeMs;
}

function nextLineStart(lines: StudioLine[], index: number): number | null {
    const next = lines[index + 1];
    if (!next) return null;
    return next.words[0]?.timeMs ?? next.timeMs;
}

/** Keeps a dragged marker between its neighbours, snapped to 10 ms. */
export function clampMarkerTime(
    lines: StudioLine[],
    lineIndex: number,
    wordIndex: number,
    ms: number,
): number {
    const line = lines[lineIndex];
    if (!line) return snapMs(ms);
    const lower =
        wordIndex > 0 && wordIndex < line.words.length
            ? line.words[wordIndex - 1].timeMs + 30
            : previousLineEnd(lines, lineIndex) + 30;
    const nextWord =
        wordIndex >= 0 && wordIndex + 1 < line.words.length
            ? line.words[wordIndex + 1].timeMs
            : nextLineStart(lines, lineIndex);
    const upper = nextWord === null ? Number.POSITIVE_INFINITY : nextWord - 30;
    return Math.min(Math.max(snapMs(ms), lower), Math.max(lower, upper));
}

/**
 * Word starts are authoritative; line starts and word ends are rebuilt from
 * them so dragging one marker can never leave the file with crossed tags.
 */
export function normalizeStudioLines(lines: StudioLine[]): StudioLine[] {
    const out: StudioLine[] = [];
    let floor = 0;
    for (const line of lines) {
        const text = line.text.trim();
        if (!text) continue;
        let time = Math.max(floor, Math.round(line.timeMs));
        const words: StudioWord[] = [];
        if (line.words.length > 0) {
            let wordFloor = time;
            for (const word of line.words) {
                const wordTime = Math.max(wordFloor, snapMs(word.timeMs));
                words.push({ timeMs: wordTime, text: word.text });
                wordFloor = wordTime + 30;
            }
            time = words[0].timeMs;
            floor = words[words.length - 1].timeMs + 50;
        } else {
            floor = time + 200;
        }
        out.push({ timeMs: time, text, words });
    }
    return out;
}

export function buildStudioLrc(lines: StudioLine[]): string {
    const normalized = normalizeStudioLines(lines);
    return normalized
        .map((line, index) => {
            if (line.words.length === 0) {
                return `[${lrcTimestamp(line.timeMs)}]${line.text}`;
            }
            const nextLine = normalized[index + 1]?.timeMs;
            const tokens = line.words.map((word, wordIndex) => {
                const next = line.words[wordIndex + 1]?.timeMs ?? nextLine;
                const end = next
                    ? Math.max(word.timeMs + 40, Math.min(next - 10, word.timeMs + 1200))
                    : word.timeMs + 600;
                return `<${lrcTimestamp(word.timeMs)}>${word.text}<${lrcTimestamp(end)}>`;
            });
            return `[${lrcTimestamp(line.timeMs)}]${tokens.join(' ')}`;
        })
        .join('\n');
}
