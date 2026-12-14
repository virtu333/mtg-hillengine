import { useRef } from "react";

/**
 * A press on a card that moved this recently is dropped: the player was
 * already committed to the click when the row slid a different card (or a
 * different spot of the same card) under the pointer.
 */
export const SETTLE_MS = 300;

/** One card or pile in a row, with where its left edge is drawn. */
export interface Placed {
  /** What the player aims at: a card's id, or a pile's name and tapped state. */
  key: string;
  x: number;
}

export interface SettleMemory {
  x: Map<string, number>;
  movedAt: Map<string, number>;
}

/**
 * Stamps every entry whose position changed, or that is new, with `now`.
 * Pure over the memory it is given, so it can be tested without React.
 */
export function stampMoves(memory: SettleMemory, placed: readonly Placed[], now: number): void {
  const seen = new Set<string>();
  for (const { key, x } of placed) {
    seen.add(key);
    const before = memory.x.get(key);
    if (before === undefined || Math.abs(before - x) > 1) memory.movedAt.set(key, now);
    memory.x.set(key, x);
  }
  for (const key of [...memory.x.keys()]) {
    if (!seen.has(key)) {
      memory.x.delete(key);
      memory.movedAt.delete(key);
    }
  }
}

/**
 * When each card in a row last moved. Recomputed on every render of the row;
 * a card whose place did not change keeps its old stamp, so the map's values
 * only change for cards that moved.
 */
export function useMovedAt(placed: readonly Placed[]): ReadonlyMap<string, number> {
  const memory = useRef<SettleMemory>({ x: new Map(), movedAt: new Map() });
  const signature = placed.map((p) => `${p.key}@${Math.round(p.x)}`).join("|");
  const last = useRef<string | null>(null);
  if (last.current !== signature) {
    last.current = signature;
    stampMoves(memory.current, placed, performance.now());
  }
  return memory.current.movedAt;
}

/** True when a press at `now` should be dropped because the card just moved. */
export function movedTooRecently(movedAt: number | undefined, now: number): boolean {
  return movedAt !== undefined && now - movedAt < SETTLE_MS;
}
