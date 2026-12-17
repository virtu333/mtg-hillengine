import { useCallback, useMemo } from "react";

import { HIDDEN_CARD_NAME } from "../../adapter/types.ts";
import type {
  ChosenAttribute,
  DelayedTriggerView,
  GameState,
  KeywordKind,
  ObjectId,
  PlayerId,
  ThisTurnChange,
} from "../../adapter/types.ts";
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
 * `notes` are the full lines for the hover preview; `look` is what the card's
 * frame draws (a violet edge for leaving, a sleeve for borrowed). All of it is
 * read from engine state and engine-derived views.
 */
export interface ObjectMarks {
  tags: string[];
  notes: string[];
  look: CardLook;
}

/** States a battlefield card draws on itself, read from the engine's views. */
export interface CardLook {
  /** A delayed trigger takes it off the battlefield at a set step (warp, unearth). */
  leaving: boolean;
  /** Someone other than its owner controls it. */
  borrowed: boolean;
  /** What an effect ending this turn changed (P/T, creature, control, abilities). */
  thisTurn: readonly ThisTurnChange[];
  /** Keyword kinds it has only until the end of the turn or combat. */
  briefKeywords: readonly KeywordKind[];
  /** Of those, the kinds that end with combat. */
  combatKeywords: readonly KeywordKind[];
  /** How far this turn's effects moved its power and toughness (now minus without them). */
  powerChange: number | null;
  toughnessChange: number | null;
  /** An effect has taken all its abilities. */
  lostAbilities: boolean;
  /** Its controller's next untap step won't untap it. */
  doesntUntap: boolean;
}

export const PLAIN_LOOK: CardLook = {
  leaving: false,
  borrowed: false,
  thisTurn: [],
  briefKeywords: [],
  combatKeywords: [],
  powerChange: null,
  toughnessChange: null,
  lostAbilities: false,
  doesntUntap: false,
};

const NONE: ObjectMarks = { tags: [], notes: [], look: PLAIN_LOOK };

export function buildObjectMarks(gameState: GameState | null | undefined): Map<ObjectId, ObjectMarks> {
  const marks = new Map<ObjectId, ObjectMarks>();
  if (!gameState) return marks;
  const entryFor = (id: ObjectId): ObjectMarks => {
    let entry = marks.get(id);
    if (!entry) {
      entry = { tags: [], notes: [], look: PLAIN_LOOK };
      marks.set(id, entry);
    }
    return entry;
  };
  const add = (id: ObjectId, tag: string | null, note: string | null) => {
    const entry = entryFor(id);
    if (tag && !entry.tags.includes(tag)) entry.tags.push(tag);
    if (note && !entry.notes.includes(note)) entry.notes.push(note);
  };
  const setLook = (id: ObjectId, change: Partial<CardLook>) => {
    const entry = entryFor(id);
    entry.look = { ...entry.look, ...change };
  };
  const derived = gameState.derived;
  const lostAll = new Set(derived?.lost_all_abilities ?? []);
  const doesntUntap = new Set(derived?.doesnt_untap ?? []);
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
      // The copy shows the copied card's printing (printed_ref); its name can
      // differ when the copy keeps its own (Superior Spider-Man).
      else if (!obj.is_token && copied.has(id)) add(id, "Copy", `A copy of ${obj.printed_ref?.face_name ?? obj.name}.`);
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
    const changes = derived?.this_turn_changes?.[String(id)];
    const borrowed = obj.owner !== obj.controller;
    if (changes || borrowed || lostAll.has(id) || doesntUntap.has(id)) {
      setLook(id, {
        borrowed,
        thisTurn: changes?.changed ?? [],
        briefKeywords: changes?.keywords ?? [],
        combatKeywords: changes?.keywords_until_combat ?? [],
        powerChange: changes?.power_change ?? null,
        toughnessChange: changes?.toughness_change ?? null,
        lostAbilities: lostAll.has(id),
        doesntUntap: doesntUntap.has(id),
      });
    }
    if (borrowed) {
      const owner = getPlayerDisplayName(obj.owner, undefined, "seat");
      const back = changes?.changed?.includes("Control") ? " It goes back at the end of the turn." : "";
      add(id, null, `${owner} owns it.${back}`);
    }
    if (lostAll.has(id)) {
      add(id, null, changes?.changed?.includes("LostAbilities") ? "No abilities until the end of the turn." : "It has no abilities.");
    }
    if (doesntUntap.has(id)) add(id, null, "It doesn't untap during its controller's next untap step.");
    if (obj.phase_status?.status === "PhasedOut") add(id, null, "Phased out: treated as though it doesn't exist until its controller's next untap step.");
  }
  for (const trigger of derived?.delayed_triggers ?? []) {
    for (const id of trigger.objects ?? []) {
      if (gameState.objects[id]?.zone !== "Battlefield") continue;
      // A permanent leaving at a set step draws a violet edge instead of a
      // tag; the hover still says what happens and when.
      if (trigger.removes_from_battlefield) {
        add(id, null, trigger.text);
        setLook(id, { leaving: true });
      } else {
        add(id, trigger.label, trigger.text);
      }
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
  const look = marks.look;
  if (look === PLAIN_LOOK) return marks.tags.join("|");
  const flags = [
    look.leaving ? "leaving" : "",
    look.borrowed ? "borrowed" : "",
    look.lostAbilities ? "lost" : "",
    look.doesntUntap ? "untap" : "",
    ...look.thisTurn,
    ...look.briefKeywords,
    ...look.combatKeywords.map((kind) => `combat:${kind}`),
    look.powerChange != null ? `p${look.powerChange}` : "",
    look.toughnessChange != null ? `t${look.toughnessChange}` : "",
  ].filter(Boolean);
  return [...marks.tags, ...flags].join("|");
}
