import assert from 'node:assert/strict';
import test from 'node:test';
import {
    buildStudioLrc,
    clampMarkerTime,
    normalizeStudioLines,
    snapMs,
    type StudioLine,
} from './lyrics-timing.ts';

const lines: StudioLine[] = [
    {
        timeMs: 1000,
        text: 'Hola mundo',
        words: [
            { timeMs: 1000, text: 'Hola' },
            { timeMs: 1500, text: 'mundo' },
        ],
    },
    { timeMs: 3000, text: 'solo línea', words: [] },
];

test('snapMs rounds to 10 ms', () => {
    assert.equal(snapMs(3044), 3040);
    assert.equal(snapMs(3046), 3050);
});

test('clampMarkerTime keeps a marker between its neighbours', () => {
    assert.equal(clampMarkerTime(lines, 0, 1, 500), 1030);
    assert.equal(clampMarkerTime(lines, 0, 0, 5000), 1470);
    assert.equal(clampMarkerTime(lines, 0, 1, 5000), 2970);
    assert.equal(clampMarkerTime(lines, 1, -1, 3044), 3040);
    assert.equal(clampMarkerTime(lines, 0, 1, 2600), 2600);
});

test('normalizeStudioLines drops empty lines and rebuilds a safe order', () => {
    const normalized = normalizeStudioLines([
        { timeMs: 5000, text: '   ', words: [] },
        {
            timeMs: 100,
            text: ' Dos ',
            words: [
                { timeMs: 90, text: 'Dos' },
                { timeMs: 95, text: 'veces' },
            ],
        },
        { timeMs: 50, text: 'antes', words: [] },
    ]);
    assert.deepEqual(normalized, [
        {
            timeMs: 100,
            text: 'Dos',
            words: [
                { timeMs: 100, text: 'Dos' },
                { timeMs: 130, text: 'veces' },
            ],
        },
        { timeMs: 180, text: 'antes', words: [] },
    ]);
});

test('buildStudioLrc writes word tags with ends before the next start', () => {
    assert.equal(
        buildStudioLrc(lines),
        [
            '[00:01.00]<00:01.00>Hola<00:01.49> <00:01.50>mundo<00:02.70>',
            '[00:03.00]solo línea',
        ].join('\n'),
    );
});
