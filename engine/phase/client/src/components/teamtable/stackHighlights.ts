import { useMemo } from "react";

import type { GameObject, ObjectId, PlayerId, StackEntry, StackEntryDisplay } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { useTableStore } from "./tableStore.ts";

export interface StackMark {
  kind: "target" | "source";
}

/** The card a stack entry came from, for abilities (spells are on the stack themselves). */
export function stackEntrySource(entry: StackEntry): ObjectId | null {
  switch (entry.kind.type) {
    case "ActivatedAbility":
    case "TriggeredAbility":
      return entry.kind.data.source_id;
    // Equip, crew, saddle, station, ninjutsu.
    case "KeywordAction":
      return entry.source_id;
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
    for (const t of detail?.targets ?? []) {
      if ("Object" in t.target) objects.set(t.target.Object, { kind: "target" });
      else players.set(t.target.Player, { kind: "target" });
    }
    if (focus != null) {
      const source = stackEntrySource(entry);
      if (source != null && !objects.has(source)) objects.set(source, { kind: "source" });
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

/** A spell or ability aimed at something. `obj` is missing when its source is gone. */
export interface Aim {
  id: ObjectId;
  obj?: GameObject;
  detail?: StackEntryDisplay;
}

/**
 * The card behind each spell or ability on the stack, by what it points at:
 * drawn as a small badge on every target, so both players see where the whole
 * stack is aimed. The next to resolve comes first; a card pointing twice at
 * the same thing shows once.
 */
export function useTargetArt(): { objects: Map<ObjectId, Aim[]>; players: Map<PlayerId, Aim[]> } {
  const stack = useGameStore((s) => s.gameState?.stack);
  const cards = useGameStore((s) => s.gameState?.objects);
  const details = useGameStore((s) => s.gameState?.derived?.stack_entry_details);
  return useMemo(() => {
    const objects = new Map<ObjectId, Aim[]>();
    const players = new Map<PlayerId, Aim[]>();
    for (const entry of [...(stack ?? [])].reverse()) {
      const detail = details?.[String(entry.id)];
      const source = stackEntrySource(entry);
      const obj = cards?.[entry.id] ?? (source != null ? cards?.[source] : undefined);
      if (!obj && !detail?.source_name) continue;
      const aim: Aim = { id: obj?.id ?? source ?? entry.id, obj, detail };
      const add = <K,>(map: Map<K, Aim[]>, key: K) => {
        const seen = map.get(key) ?? [];
        if (!seen.some((other) => other.id === aim.id)) map.set(key, [...seen, aim]);
      };
      for (const { target } of detail?.targets ?? []) {
        if ("Object" in target) add(objects, target.Object);
        else add(players, target.Player);
      }
    }
    return { objects, players };
  }, [stack, cards, details]);
}
