/**
 * Motion timings for the team table. Every number here is fixed per kind of
 * motion: nothing scales with what a card is or with anything a player can't
 * see, so two clients showing the same public change move for the same time.
 *
 * Movement stays at or under ~200 ms. Marks (a life change, a hit, a trigger's
 * source) don't move; they fade over a longer time and never block anything.
 */

export type MotionLevel = "full" | "reduced" | "off";

/** A card moving between two places on the table. */
export const MOVE_MS = 160;
/** Longest a single move may take, for the longest flights across the table. */
export const MOVE_MAX_MS = 200;
/** Cards shifting in a row or hand because another card came or went. */
export const REFLOW_MS = 140;
/** Something appearing or leaving with nowhere to come from or go to. */
export const FADE_MS = 140;
/** Reduced motion: fades only, a little shorter. */
export const REDUCED_FADE_MS = 120;
/** P/T, counters and the life circle when they change (full motion only). */
export const PULSE_MS = 160;
/** Several cards from the same place in one update (opening hand, draw two). */
export const STAGGER_MAX_MS = 28;
/** The whole stagger of one group stays under this, whatever the count. */
export const STAGGER_TOTAL_MS = 70;
/** A creature that was dealt damage: red outline fading out. */
export const HIT_MS = 450;
/** The source of a trigger or ability that just went on the stack: gold outline fading out. */
export const SOURCE_MS = 600;
/** How long a life change stays beside the life total after the last change. */
export const LIFE_HOLD_MS = 1600;
export const LIFE_FADE_MS = 200;
/** Optimistic feedback for your own click is dropped if the engine hasn't answered by then. */
export const INTENT_TIMEOUT_MS = 900;
/** More moving cards than this in one update is a jump (new game, reconnect): snap instead. */
export const MAX_ANIMATED = 48;

/** Ease-out: fast start, so a card has mostly arrived by the time the eye follows it. */
export const EASE_OUT = "cubic-bezier(0.2, 0.7, 0.2, 1)";
export const EASE_IN_OUT = "cubic-bezier(0.4, 0, 0.2, 1)";

/** Flight time grows a little with distance (table units), capped at MOVE_MAX_MS. */
export function moveDuration(distance: number): number {
  return Math.round(Math.min(MOVE_MAX_MS, MOVE_MS + Math.max(0, distance - 400) / 25));
}

/** Delay of the i-th of n cards arriving from one place. */
export function staggerDelay(index: number, count: number): number {
  if (count <= 1) return 0;
  const step = Math.min(STAGGER_MAX_MS, STAGGER_TOTAL_MS / (count - 1));
  return Math.round(index * step);
}

/**
 * A late card in a staggered group moves a little faster, so the whole group
 * has landed by MOVE_MAX_MS after the update, like a single card would.
 */
export function withinGroup(duration: number, delay: number): number {
  return Math.max(0, Math.min(duration, MOVE_MAX_MS - delay));
}
