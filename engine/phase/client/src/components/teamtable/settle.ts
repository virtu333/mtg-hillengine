import { useRef } from "react";

import type { ObjectId } from "../../adapter/types.ts";

/**
 * A press on a card that moved this recently is dropped: the player was
 * already committed to the click when the row slid a different card (or a
 * different spot of the same card) under the pointer.
 */
export const SETTLE_MS = 300;

/** One card or pile in a row, with where the part of it that shows begins. */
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

/** What the player last pressed: the card or pile, tapped or not. */
interface LastPress {
  ids: readonly ObjectId[];
  tapped: boolean;
}
let lastPress: LastPress | null = null;

export function rememberPress(ids: readonly ObjectId[], tapped: boolean): void {
  lastPress = { ids, tapped };
}

/**
 * Pressing the same pile again is aimed at it, wherever it slid: tapping one
 * land of a pile recentres the row, and the next click takes the next land.
 * The land that click tapped is now in another pile, so it doesn't count.
 */
export function pressedLast(ids: readonly ObjectId[], tapped: boolean): boolean {
  return lastPress !== null && lastPress.tapped === tapped && ids.some((id) => lastPress!.ids.includes(id));
}

/** True when a press at `now` should be dropped because the card just moved. */
export function movedTooRecently(movedAt: number | undefined, now: number): boolean {
  return movedAt !== undefined && now - movedAt < SETTLE_MS;
}
