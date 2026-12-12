import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FLOATING_BOUNDS_KEY, readFloatingBounds } from './floating-bounds.ts';

function storage(raw: string | null) {
    return { getItem: (key: string) => (key === FLOATING_BOUNDS_KEY ? raw : null) };
}

test('readFloatingBounds returns the stored logical bounds', () => {
    const raw = JSON.stringify({ x: 120, y: 80, width: 360, height: 440 });
    assert.deepEqual(readFloatingBounds(storage(raw)), { x: 120, y: 80, width: 360, height: 440 });
});

test('readFloatingBounds is null without a stored value', () => {
    assert.equal(readFloatingBounds(storage(null)), null);
});

test('readFloatingBounds rejects malformed JSON', () => {
    assert.equal(readFloatingBounds(storage('{oops')), null);
});

test('readFloatingBounds rejects missing or non-numeric fields', () => {
    assert.equal(
        readFloatingBounds(storage(JSON.stringify({ x: 0, y: 0, width: 360 }))),
        null,
    );
    assert.equal(
        readFloatingBounds(storage(JSON.stringify({ x: 0, y: '80', width: 360, height: 440 }))),
        null,
    );
    assert.equal(
        readFloatingBounds(storage(JSON.stringify({ x: 0, y: 0, width: 360, height: null }))),
        null,
    );
});

test('readFloatingBounds rejects unusably small rectangles', () => {
    assert.equal(
        readFloatingBounds(storage(JSON.stringify({ x: 0, y: 0, width: 120, height: 440 }))),
        null,
    );
});
