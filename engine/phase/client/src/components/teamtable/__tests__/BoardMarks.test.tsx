import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import type { ChosenAttribute, GameObject, GameState, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { Battlefield } from "../Battlefield.tsx";
import { buildObjectMarks, chosenAttributeText, marksSignature } from "../objectMarks.ts";

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

function land(id: number, name: string, chosen: ChosenAttribute[] = []): GameObject {
  return buildGameObject({
    id,
    card_id: id,
    name,
    zone: "Battlefield",
    controller: 0,
    owner: 0,
    card_types: { supertypes: [], core_types: ["Land"], subtypes: [] },
    chosen_attributes: chosen,
  }) as GameObject;
}

function board(objects: GameObject[]): GameState {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: priority,
    objects: Object.fromEntries(objects.map((o) => [o.id, o])),
    battlefield: objects.map((o) => o.id),
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: priority, legalActions: [] });
  return state;
}

afterEach(() => {
  cleanup();
  useGameStore.setState({ gameState: null, waitingFor: null });
});

describe("team table: chosen values on permanents", () => {
  it("draws each Passage's land type and keeps different types in different piles", () => {
    board([
      land(1, "Multiversal Passage", [{ type: "BasicLandType", value: "Island" }]),
      land(2, "Multiversal Passage", [{ type: "BasicLandType", value: "Swamp" }]),
      land(3, "Multiversal Passage", [{ type: "BasicLandType", value: "Island" }]),
    ]);
    render(<Battlefield near={0} far={1} stageWidth={1600} sideInset={200} />);
    expect(screen.getByText("Island")).toBeInTheDocument();
    expect(screen.getByText("Swamp")).toBeInTheDocument();
    // Two Islands share a pile; the Swamp stands alone.
    expect(screen.getByText("×2")).toBeInTheDocument();
  });

  it("names a creature type, a card name and a player plainly", () => {
    expect(chosenAttributeText({ type: "CreatureType", value: "Elf" })?.tag).toBe("Elf");
    expect(chosenAttributeText({ type: "CardName", value: "Urza's Saga" })).toEqual({
      tag: "Named: Urza's Saga",
      note: "Chosen name: Urza's Saga.",
    });
    expect(chosenAttributeText({ type: "TwoColors", value: ["White", "Blue"] })?.tag).toBe("White/Blue");
  });

  it("splits marks by signature", () => {
    const state = board([
      land(1, "Cavern of Souls", [{ type: "CreatureType", value: "Elf" }]),
      land(2, "Cavern of Souls", [{ type: "CreatureType", value: "Human" }]),
    ]);
    const marks = buildObjectMarks(state);
    expect(marks.get(1)?.notes).toEqual(["Chosen creature type: Elf."]);
    expect(marksSignature(marks.get(1)!)).not.toBe(marksSignature(marks.get(2)!));
  });
});

describe("team table: copies, prepared spells and linked exile", () => {
  it("marks token copies, copies, a prepared creature and cards exiled with a permanent", () => {
    const tokenCopy = { ...land(1, "Llanowar Elves"), is_token: true, display_source: "Card" } as GameObject;
    const plainToken = { ...land(2, "Treasure"), is_token: true, display_source: "Token" } as GameObject;
    // Superior Spider-Man copying Uldaros Theorix keeps its own name; the copy
    // shows Uldaros's printing (playtest review 2026-12-17: the note named Spider-Man).
    const clone = { ...land(3, "Superior Spider-Man"), printed_ref: { oracle_id: "uldaros", face_name: "Uldaros Theorix" } } as GameObject;
    const cultivator = { ...land(4, "Carnivorous Cultivator"), prepared: true } as GameObject;
    const enroot = buildGameObject({ id: 5, name: "Enroot", zone: "Exile", prepared_copy_source: 4 }) as GameObject;
    const seamRip = land(6, "Seam Rip");
    const bolt = buildGameObject({ id: 7, name: "Lightning Bolt", zone: "Exile" }) as GameObject;
    const hidden = buildGameObject({ id: 8, name: "Hidden Card", zone: "Exile", face_down: true }) as GameObject;
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
      objects: Object.fromEntries([tokenCopy, plainToken, clone, cultivator, enroot, seamRip, bolt, hidden].map((o) => [o.id, o])),
      battlefield: [1, 2, 3, 4, 6],
      derived: { copied_permanents: [3], linked_exile_ids: { "6": [7, 8] } } as GameState["derived"],
    });
    const marks = buildObjectMarks(state);
    expect(marks.get(1)?.tags).toEqual(["Token"]);
    expect(marks.get(2)).toBeUndefined();
    expect(marks.get(3)?.tags).toEqual(["Copy"]);
    expect(marks.get(3)?.notes).toEqual(["A copy of Uldaros Theorix."]);
    expect(marks.get(4)?.tags).toEqual(["Prepared"]);
    expect(marks.get(4)?.notes[0]).toMatch(/Enroot/);
    expect(marks.get(6)?.tags).toEqual(["Exiled: 2 cards"]);
    expect(marks.get(6)?.notes).toEqual(["Exiled with this: Lightning Bolt, a face-down card."]);
  });
});

describe("team table: telling same-named attackers apart", () => {
  it("says in the preview which of two same-named attackers a creature blocks", async () => {
    const { renderHook } = await import("@testing-library/react");
    const { useCombatMarks, attackerNumber } = await import("../Combat.tsx");
    const elf = (id: number) => buildGameObject({ id, name: "Llanowar Elves", zone: "Battlefield", controller: 0 }) as GameObject;
    const vampire = buildGameObject({ id: 9, name: "Salt Vampire", zone: "Battlefield", controller: 1 }) as GameObject;
    const bear = buildGameObject({ id: 4, name: "Grizzly Bears", zone: "Battlefield", controller: 0 }) as GameObject;
    const attack = (id: number) => ({ object_id: id, defending_player: 1, attack_target: { type: "Player", data: 1 }, blocked: id === 2 });
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
      waiting_for: priority,
      objects: { 1: elf(1), 2: elf(2), 3: elf(3), 4: bear, 9: vampire },
      battlefield: [1, 2, 3, 4, 9],
      combat: {
        attackers: [attack(1), attack(2), attack(3), attack(4)],
        blocker_assignments: { "2": [9] },
        blocker_to_attacker: { "9": [2] },
      } as unknown as GameState["combat"],
    });
    useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: priority, legalActions: [] });
    expect(attackerNumber(state, 2)).toBe("#2");
    expect(attackerNumber(state, 4)).toBe("");
    const { result } = renderHook(() => useCombatMarks());
    // The blocker stands against its attacker, so the words are for the preview.
    expect(result.current(2).chip).toBeNull();
    expect(result.current(2).note).toMatch(/Blocked by Salt Vampire\.$/);
    expect(result.current(9).chip).toBeNull();
    expect(result.current(9).note).toBe("Blocks Llanowar Elves #2.");
    expect(result.current(4).chip).toBeNull();
    // The same number is in the attacker's own preview, so it can be found.
    expect(result.current(2).note).toMatch(/^#2\./);
  });

  it("labels everyone in a group where one creature blocks two, since standing together can't say who blocks whom", async () => {
    const { renderHook } = await import("@testing-library/react");
    const { useCombatMarks } = await import("../Combat.tsx");
    const card = (id: number, name: string, controller: number) => buildGameObject({ id, name, zone: "Battlefield", controller }) as GameObject;
    const attack = (id: number) => ({ object_id: id, defending_player: 1, attack_target: { type: "Player", data: 1 }, blocked: true });
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
      waiting_for: priority,
      objects: { 1: card(1, "Llanowar Elves", 0), 2: card(2, "Llanowar Elves", 0), 3: card(3, "Grizzly Bears", 0), 7: card(7, "Palace Guard", 1), 8: card(8, "Salt Vampire", 1), 9: card(9, "Shock Troops", 1) },
      battlefield: [1, 2, 3, 7, 8, 9],
      combat: {
        attackers: [attack(1), attack(2), attack(3)],
        blocker_assignments: { "1": [7, 8], "2": [7], "3": [9] },
        blocker_to_attacker: { "7": [1, 2], "8": [1], "9": [3] },
      } as unknown as GameState["combat"],
    });
    useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: priority, legalActions: [] });
    const { result } = renderHook(() => useCombatMarks());
    expect([1, 2, 3, 7, 8, 9].map((id) => result.current(id).chip)).toEqual([
      "#1", "#2", null, "Blocks Llanowar Elves #1, Llanowar Elves #2", "Blocks Llanowar Elves #1", null,
    ]);
  });
});
