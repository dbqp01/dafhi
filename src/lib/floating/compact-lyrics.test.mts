import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { LyricsLine } from '../types.ts';
import {
    activeLineIndex,
    clamp01,
    lineEndMs,
    lineFill,
    lyricWindow,
    wordFills,
} from './compact-lyrics.ts';

function line(timeMs: number, text: string, words: LyricsLine['words'] = []): LyricsLine {
    return { timeMs, text, words };
}

const lines = [line(0, 'one'), line(1_000, 'two'), line(2_500, 'three')];

test('activeLineIndex is -1 before the first line', () => {
    assert.equal(activeLineIndex(lines, -1), -1);
});

test('activeLineIndex lands on the line at its exact start', () => {
    assert.equal(activeLineIndex(lines, 2_500), 2);
});

test('activeLineIndex stays on the last started line', () => {
    assert.equal(activeLineIndex(lines, 1_200), 1);
    assert.equal(activeLineIndex(lines, 9_000), 2);
});

test('activeLineIndex handles an empty list', () => {
    assert.equal(activeLineIndex([], 500), -1);
});

test('lineEndMs uses the next line, with a 4s hold on the last one', () => {
    assert.equal(lineEndMs(lines, 0), 1_000);
    assert.equal(lineEndMs(lines, 2), 6_500);
    assert.equal(lineEndMs(lines, 3), 0);
});

test('lineFill sweeps from 0 to 1 between line starts', () => {
    assert.equal(lineFill(lines, 0, 0), 0);
    assert.equal(lineFill(lines, 0, 500), 0.5);
    assert.equal(lineFill(lines, 0, 1_500), 1);
});

test('clamp01 clamps and guards NaN', () => {
    assert.equal(clamp01(-2), 0);
    assert.equal(clamp01(0.25), 0.25);
    assert.equal(clamp01(3), 1);
    assert.equal(clamp01(Number.NaN), 0);
});

test('wordFills is null without real word timings', () => {
    assert.equal(wordFills(line(0, 'plain'), 1_000, 500), null);
    assert.equal(
        wordFills(
            line(0, 'spread', [
                { timeMs: 0, endMs: null, text: 'spread', synthetic: true },
            ]),
            1_000,
            500,
        ),
        null,
    );
});

test('wordFills sweeps each real word and saturates past ones', () => {
    const withWords = line(1_000, 'a b', [
        { timeMs: 1_000, endMs: 1_400, text: 'a', synthetic: false },
        { timeMs: 1_400, endMs: 1_800, text: 'b', synthetic: false },
    ]);
    assert.deepEqual(wordFills(withWords, 2_500, 900), [0, 0]);
    assert.deepEqual(wordFills(withWords, 2_500, 1_200), [0.5, 0]);
    assert.deepEqual(wordFills(withWords, 2_500, 1_600), [1, 0.5]);
    assert.deepEqual(wordFills(withWords, 2_500, 2_000), [1, 1]);
});

test('wordFills falls back to the next word start when endMs is absent', () => {
    const withWords = line(0, 'a b', [
        { timeMs: 0, endMs: null, text: 'a', synthetic: false },
        { timeMs: 1_000, endMs: null, text: 'b', synthetic: false },
    ]);
    assert.deepEqual(wordFills(withWords, 2_000, 250), [0.25, 0]);
});

test('lyricWindow centers on the active line and clamps at both ends', () => {
    assert.deepEqual(lyricWindow(5, -1), { start: 0, end: 3 });
    assert.deepEqual(lyricWindow(5, 0), { start: 0, end: 3 });
    assert.deepEqual(lyricWindow(5, 2), { start: 1, end: 4 });
    assert.deepEqual(lyricWindow(5, 4), { start: 2, end: 5 });
});

test('lyricWindow degrades for short and empty lists', () => {
    assert.deepEqual(lyricWindow(2, 8), { start: 0, end: 2 });
    assert.deepEqual(lyricWindow(1, 0), { start: 0, end: 1 });
    assert.deepEqual(lyricWindow(0, 0), { start: 0, end: 0 });
});
