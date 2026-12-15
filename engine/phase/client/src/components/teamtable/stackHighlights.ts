import { useMemo } from "react";

import type { ObjectId, PlayerId, StackEntry } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useTableStore } from "./tableStore.ts";

export interface StackMark {
  kind: "target" | "source";
  /** Name of the spell or ability pointing at it, shown as a chip on targets. */
  chip: string | null;
}

/** The permanent a stack entry came from, for abilities (spells are on the stack themselves). */
export function stackEntrySource(entry: StackEntry): ObjectId | null {
  switch (entry.kind.type) {
    case "ActivatedAbility":
    case "TriggeredAbility":
      return entry.kind.data.source_id;
    default:
      return null;
  }
}

/**
 * What the stack points at on the board: the targets of the hovered stack
 * entry (or of the top entry when none is hovered), and the hovered entry's
 * source. Targets come from the engine's stack display details.
 */
export function useStackHighlights(): {
  objects: Map<ObjectId, StackMark>;
  players: Map<PlayerId, StackMark>;
} {
  const stack = useGameStore((s) => s.gameState?.stack);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  const focus = useTableStore((s) => s.stackFocusId);
  return useMemo(() => {
    const objects = new Map<ObjectId, StackMark>();
    const players = new Map<PlayerId, StackMark>();
    if (!stack || stack.length === 0) return { objects, players };
    const entry = (focus != null ? stack.find((e) => e.id === focus) : undefined) ?? stack[stack.length - 1];
    const detail = details?.[String(entry.id)];
    const name = detail?.source_name ?? null;
    for (const t of detail?.targets ?? []) {
      if ("Object" in t.target) objects.set(t.target.Object, { kind: "target", chip: name });
      else players.set(t.target.Player, { kind: "target", chip: name });
    }
    if (focus != null) {
      const source = stackEntrySource(entry);
      if (source != null && !objects.has(source)) objects.set(source, { kind: "source", chip: null });
    }
    return { objects, players };
  }, [stack, details, focus]);
}

/**
 * Every permanent any stack entry points at, as target or as source,
 * whichever entry is hovered. A pile holding one of these opens up so the
 * marked copy is the one shown.
 */
export function useStackObjectIds(): ReadonlySet<ObjectId> {
  const stack = useGameStore((s) => s.gameState?.stack);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  return useMemo(() => {
    const ids = new Set<ObjectId>();
    for (const entry of stack ?? []) {
      for (const t of details?.[String(entry.id)]?.targets ?? []) {
        if ("Object" in t.target) ids.add(t.target.Object);
      }
      const source = stackEntrySource(entry);
      if (source != null) ids.add(source);
    }
    return ids;
  }, [stack, details]);
}
