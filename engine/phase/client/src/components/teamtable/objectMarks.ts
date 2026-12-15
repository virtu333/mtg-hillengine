import { useCallback, useMemo } from "react";

import type { DelayedTriggerView, GameState, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";

/**
 * Lasting facts about a permanent that both players know at a paper table but
 * the card image doesn't show: a pending delayed trigger on it (warp's
 * end-step exile, earthbend's return). `tags` are a few words drawn on the
 * card; `notes` are the full lines for the hover preview. All of it is read
 * from engine-derived state.
 */
export interface ObjectMarks {
  tags: string[];
  notes: string[];
}

const NONE: ObjectMarks = { tags: [], notes: [] };

export function buildObjectMarks(gameState: GameState | null | undefined): Map<ObjectId, ObjectMarks> {
  const marks = new Map<ObjectId, ObjectMarks>();
  if (!gameState) return marks;
  const add = (id: ObjectId, tag: string | null, note: string | null) => {
    const entry = marks.get(id) ?? { tags: [], notes: [] };
    if (tag && !entry.tags.includes(tag)) entry.tags.push(tag);
    if (note && !entry.notes.includes(note)) entry.notes.push(note);
    marks.set(id, entry);
  };
  for (const trigger of gameState.derived?.delayed_triggers ?? []) {
    for (const id of trigger.objects ?? []) {
      if (gameState.objects[id]?.zone === "Battlefield") add(id, trigger.label, trigger.text);
    }
  }
  return marks;
}

export function useObjectMarks(): (id: ObjectId) => ObjectMarks {
  const gameState = useGameStore((s) => s.gameState);
  const marks = useMemo(() => buildObjectMarks(gameState), [gameState]);
  return useCallback((id: ObjectId) => marks.get(id) ?? NONE, [marks]);
}

/**
 * Delayed triggers a player is waiting on that no permanent on the
 * battlefield carries (a Pact's upkeep payment, a card returning from exile).
 * They go on the controller's plate.
 */
export function plateDelayedTriggers(
  gameState: GameState | null | undefined,
  player: PlayerId,
): DelayedTriggerView[] {
  if (!gameState) return [];
  return (gameState.derived?.delayed_triggers ?? []).filter(
    (trigger) =>
      trigger.controller === player
      && !(trigger.objects ?? []).some((id) => gameState.objects[id]?.zone === "Battlefield"),
  );
}

/** Marks that split a pile: cards that differ in them are not the same card. */
export function marksSignature(marks: ObjectMarks): string {
  return marks.tags.join("|");
}
