import type { FloatingBounds } from '../types';

/** Shared by the floating window (writer) and the main window (reader). */
export const FLOATING_BOUNDS_KEY = 'ciacco.floating.bounds';

const FIELDS = ['x', 'y', 'width', 'height'] as const;

/** Stored bounds are logical pixels; anything malformed falls back to the default corner. */
export function readFloatingBounds(storage: Pick<Storage, 'getItem'>): FloatingBounds | null {
    try {
        const raw = storage.getItem(FLOATING_BOUNDS_KEY);
        if (!raw) return null;
        const value = JSON.parse(raw) as Record<string, unknown>;
        const bounds = {} as FloatingBounds;
        for (const field of FIELDS) {
            const entry = value[field];
            if (typeof entry !== 'number' || !Number.isFinite(entry)) return null;
            bounds[field] = entry;
        }
        if (bounds.width < 200 || bounds.height < 200) return null;
        return bounds;
    } catch {
        return null;
    }
}
