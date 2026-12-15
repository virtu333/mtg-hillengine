import { useCallback, useMemo } from "react";

import { HIDDEN_CARD_NAME } from "../../adapter/types.ts";
import type { ChosenAttribute, DelayedTriggerView, GameState, ObjectId, PlayerId } from "../../adapter/types.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { getPlayerDisplayName } from "../../stores/multiplayerStore.ts";
import { shouldRenderCardBack } from "../../viewmodel/cardProps.ts";
import { getKeywordDisplayText } from "../../viewmodel/keywordProps.ts";

/**
 * Lasting facts about a permanent that both players know at a paper table but
 * the card image doesn't show: what was chosen for it (Multiversal Passage's
 * land type, Cavern of Souls' creature type, Pithing Needle's card name),
 * whether it is a copy or a token copy, a prepared spell waiting in exile,
 * cards exiled with it, and a pending delayed trigger on it (warp's end-step
 * exile, earthbend's return). `tags` are a few words drawn on the card;
 * `notes` are the full lines for the hover preview. All of it is read from
 * engine state and engine-derived views.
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
  const copied = new Set(gameState.derived?.copied_permanents ?? []);
  const preparedCopies = new Map<ObjectId, string>();
  for (const obj of Object.values(gameState.objects)) {
    if (obj?.prepared_copy_source != null && obj.zone === "Exile") preparedCopies.set(obj.prepared_copy_source, obj.name);
  }
  for (const id of gameState.battlefield ?? []) {
    const obj = gameState.objects[id];
    if (!obj) continue;
    for (const attribute of obj.chosen_attributes ?? []) {
      const chosen = chosenAttributeText(attribute);
      if (chosen) add(id, chosen.tag, chosen.note);
    }
    // A token copy of a card and a copied permanent look exactly like the
    // printed card; a face-down permanent says nothing (CR 708.2).
    if (!obj.face_down) {
      if (obj.is_token && obj.display_source !== "Token") add(id, "Token", `Token copy of ${obj.name}.`);
      else if (!obj.is_token && copied.has(id)) add(id, "Copy", `A copy: it has ${obj.name}'s copiable values.`);
    }
    if (obj.prepared && !obj.face_down) {
      const spell = preparedCopies.get(id);
      add(id, "Prepared", spell ? `Prepared: ${spell} waits in exile and can be cast.` : "Prepared.");
    }
    const exiled = gameState.derived?.linked_exile_ids?.[String(id)] ?? [];
    if (exiled.length > 0) {
      const names = exiled.map((x) => {
        const card = gameState.objects[x];
        return !card || shouldRenderCardBack(card) || card.name === HIDDEN_CARD_NAME ? "a face-down card" : card.name;
      });
      add(id, exiled.length === 1 ? `Exiled: ${names[0]}` : `Exiled: ${exiled.length} cards`, `Exiled with this: ${names.join(", ")}.`);
    }
  }
  for (const trigger of gameState.derived?.delayed_triggers ?? []) {
    for (const id of trigger.objects ?? []) {
      if (gameState.objects[id]?.zone === "Battlefield") add(id, trigger.label, trigger.text);
    }
  }
  return marks;
}

/**
 * Choices made as a permanent entered or resolved, said aloud at
 * a table: the tag is the value alone ("Island", "Elf"), or a short phrase where
 * the value alone would be unclear ("Named: Urza's Saga").
 */
export function chosenAttributeText(attribute: ChosenAttribute): { tag: string; note: string } | null {
  switch (attribute.type) {
    case "BasicLandType":
      return { tag: attribute.value, note: `Chosen land type: ${attribute.value}.` };
    case "CreatureType":
      return { tag: attribute.value, note: `Chosen creature type: ${attribute.value}.` };
    case "CardName":
      return { tag: `Named: ${attribute.value}`, note: `Chosen name: ${attribute.value}.` };
    case "Color":
      return { tag: attribute.value, note: `Chosen color: ${attribute.value}.` };
    case "TwoColors":
      return {
        tag: `${attribute.value[0]}/${attribute.value[1]}`,
        note: `Chosen colors: ${attribute.value[0]} and ${attribute.value[1]}.`,
      };
    case "CardType":
      return { tag: attribute.value, note: `Chosen card type: ${attribute.value}.` };
    case "OddOrEven":
      return { tag: attribute.value, note: `Chosen: ${attribute.value.toLowerCase()}.` };
    case "Number":
      return { tag: `Chose ${attribute.value}`, note: `Chosen number: ${attribute.value}.` };
    case "Player": {
      const name = getPlayerDisplayName(attribute.value, undefined, "seat");
      return { tag: `Chose ${name}`, note: `Chosen player: ${name}.` };
    }
    case "Keyword": {
      const keyword = getKeywordDisplayText(attribute.value);
      return { tag: keyword, note: `Chosen keyword: ${keyword}.` };
    }
    case "TributeOutcome":
      return {
        tag: attribute.value === "Paid" ? "Tribute paid" : "Tribute declined",
        note: attribute.value === "Paid" ? "Tribute was paid." : "Tribute was declined.",
      };
    case "Label":
      return { tag: attribute.value, note: `Chosen: ${attribute.value}.` };
    default:
      return null;
  }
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
