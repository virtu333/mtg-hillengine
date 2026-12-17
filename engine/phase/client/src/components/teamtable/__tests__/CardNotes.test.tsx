import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import type { GameEvent, GameLogEntry, GameObject, ManaCost, SerializedAbility, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { blockedNote, changedCost, costNote } from "../cardNotes.ts";
import { eventLineEntry } from "../EventLine.tsx";
import { Hand } from "../Hand.tsx";
import { latestReveal, RevealReceipt } from "../RevealReceipt.tsx";
import { useTableStore } from "../tableStore.ts";

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;
const cost = (generic: number, shards: string[]): ManaCost => ({ type: "Cost", generic, shards } as ManaCost);

afterEach(() => {
  cleanup();
  useGameStore.setState({ gameState: null, waitingFor: null, spellCosts: {}, activationBlockReasons: {}, events: [] });
  useTableStore.setState({ peekId: null, peekNote: [] });
});

describe("team table: costs and blocked abilities", () => {
  it("shows the engine's lower cost on a hand card and says so in the preview", () => {
    const nursery = buildGameObject({
      id: 7, card_id: 7, name: "Sapling Nursery", zone: "Hand", owner: 0, controller: 0,
      mana_cost: cost(6, ["Green", "Green"]),
    }) as GameObject;
    const state = buildGameState({
      players: [buildPlayer({ id: 0, hand: [7] }), buildPlayer({ id: 1 })],
      waiting_for: priority,
      objects: { 7: nursery },
    });
    useGameStore.setState({
      gameMode: "online", gameState: state, waitingFor: priority, legalActions: [],
      spellCosts: { "7": cost(4, ["Green", "Green"]) },
    });
    const { container } = render(<Hand playerId={0} stageWidth={1600} top={0} />);
    expect(container.querySelector(".tt-cost")).not.toBeNull();
    fireEvent.mouseEnter(screen.getByRole("button", { name: "Sapling Nursery" }));
    expect(useTableStore.getState().peekNote).toContain("Costs {4}{G}{G} right now (printed {6}{G}{G}).");
  });

  it("draws no badge when the cost is the printed one", () => {
    expect(changedCost(cost(2, ["Blue"]), cost(2, ["Blue"]))).toBeNull();
    expect(changedCost(undefined, cost(2, ["Blue"]))).toBeNull();
    expect(costNote({ type: "NoCost" } as ManaCost, cost(3, []))).toBe("Costs nothing to cast right now.");
  });

  it("names the permanent that stops an ability", () => {
    const stone = buildGameObject({
      id: 3, card_id: 3, name: "Mind Stone", zone: "Battlefield",
      abilities: [{ description: "{T}: Add {C}." } as SerializedAbility],
      blocked_abilities: [{ ability_index: 0, type: "CantBeActivated", sources: [9] }],
    }) as GameObject;
    const conqueror = buildGameObject({ id: 9, card_id: 9, name: "Clarion Conqueror", zone: "Battlefield" }) as GameObject;
    expect(blockedNote(stone, { 3: stone, 9: conqueror }, undefined)).toEqual([
      "Stopped by Clarion Conqueror: {T}: Add {C}.",
    ]);
    expect(blockedNote(stone, { 3: stone }, [{ ability_index: 0, type: "CostNotPayableNow" }])).toEqual([
      "Can't be activated: {T}: Add {C}.",
      "Can't pay its cost right now: {T}: Add {C}.",
    ]);
  });
});

describe("team table: event line", () => {
  const entry = (seq: number, importance: "Essential" | "Context" | "Detail", boundary: "None" | "Phase" | "Turn" = "None") => ({
    seq, turn: 3, phase: "PreCombatMain", category: "Spell", segments: [{ type: "Text", value: `entry ${seq}` }],
    presentation: { importance, tone: "Neutral", boundary, visibility: "Public" },
  }) as unknown as GameLogEntry;

  it("shows a discard or reveal that came after the last spell, but not a step change", () => {
    expect(eventLineEntry([entry(1, "Essential"), entry(2, "Context"), entry(3, "Context", "Phase"), entry(4, "Detail")])?.seq).toBe(2);
    expect(eventLineEntry([entry(1, "Context"), entry(2, "Essential", "Turn")])?.seq).toBe(2);
  });
});

describe("team table: reveal receipt", () => {
  it("shows a revealed hand card face up with who revealed it, and skips library tops", () => {
    const elf = buildGameObject({ id: 21, card_id: 21, name: "Elvish Archdruid", zone: "Hand", owner: 1, controller: 1 }) as GameObject;
    const top = buildGameObject({ id: 22, card_id: 22, name: "Forest", zone: "Library", owner: 1, controller: 1 }) as GameObject;
    const objects = { 21: elf, 22: top };
    const reveal = (ids: number[], names: string[]) => ({ type: "CardsRevealed", data: { player: 1, card_ids: ids, card_names: names } }) as GameEvent;
    expect(latestReveal([reveal([22], ["Forest"])], objects)).toBeNull();
    expect(latestReveal([reveal([21], ["Elvish Archdruid"]), reveal([22], ["Forest"])], objects)?.ids).toEqual([21]);
    expect(latestReveal([reveal([21], ["Elvish Archdruid"])], objects)).toEqual({ player: 1, ids: [21], names: ["Elvish Archdruid"] });

    const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], objects });
    useGameStore.setState({ gameMode: "online", gameState: state, events: [reveal([21], ["Elvish Archdruid"])] });
    render(<RevealReceipt viewer={0} top={0} />);
    expect(screen.getByText(/reveals Elvish Archdruid/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Hide" }));
    expect(screen.queryByText(/reveals Elvish Archdruid/)).toBeNull();
  });
  // V0.9 live check: "You reveal Forest" from Bushwhack's search stayed after
  // the takeback that put the search back.
  it("drops a reveal when an undo or takeback puts back the board before it", () => {
    const forest = buildGameObject({ id: 31, card_id: 31, name: "Forest", zone: "Hand", owner: 0, controller: 0 }) as GameObject;
    const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], objects: { 31: forest } });
    const reveal = { type: "CardsRevealed", data: { player: 0, card_ids: [31], card_names: ["Forest"] } } as GameEvent;
    useGameStore.setState({ gameMode: "online", gameState: state, events: [reveal] });
    render(<RevealReceipt viewer={0} top={0} />);
    expect(screen.getByText(/reveal Forest/)).toBeInTheDocument();
    // A later board with the Forest still in hand keeps it.
    act(() => useGameStore.setState({ events: [], gameState: { ...state, objects: { 31: { ...forest } } } }));
    expect(screen.getByText(/reveal Forest/)).toBeInTheDocument();
    // The restored board (no events of its own) has the Forest back in the library.
    act(() => useGameStore.setState({ events: [], gameState: { ...state, objects: { 31: { ...forest, zone: "Library" } } } }));
    expect(screen.queryByText(/reveal Forest/)).toBeNull();
  });
});
