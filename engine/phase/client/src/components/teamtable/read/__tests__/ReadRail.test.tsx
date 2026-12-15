import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameEvent, GameObject, ObjectId, WaitingFor } from "../../../../adapter/types.ts";
import { TEAM_DECKS_FEED_ID } from "../../../../config/teamMode.ts";
import { setCachedFeed } from "../../../../services/feedPersistence.ts";
import { saveActiveGame, useGameStore } from "../../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../../test/factories/gameStateFactory.ts";
import { useTableStore } from "../../tableStore.ts";
import { ReadRail } from "../ReadRail.tsx";
import { useReadStore } from "../readStore.ts";
import { useReadTracking } from "../useReadTracking.ts";

/**
 * The read panel against a scripted game: Ana (seat 1) is on Izzet Prowess,
 * plays Steam Vents, and later has their hand revealed by Duress.
 */

vi.mock("../../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(() => Promise.resolve()),
}));

vi.mock("../../../card/CardImage.tsx", () => ({ CardImage: () => null }));
vi.mock("../../CardFace.tsx", () => ({ CardFace: () => null }));

const TYPES: Record<string, string[]> = {
  "Steam Vents": ["Land"],
  "Spirebluff Canal": ["Land"],
  Opt: ["Instant"],
  "Elusive Otter": ["Creature"],
  "Wild Ride": ["Sorcery"],
};
vi.mock("../../../../services/engineRuntime.ts", () => ({
  getCardFaceData: vi.fn((name: string) =>
    Promise.resolve(TYPES[name] ? { card_type: { core_types: TYPES[name] }, mana_cost: { type: "NoCost" } } : null)),
}));

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

function obj(id: ObjectId, name: string, zone: GameObject["zone"], visible = true): GameObject {
  return buildGameObject({ id, card_id: id, name, zone, owner: 1, controller: 1, display_visible_to_viewer: visible });
}

/** Puts a board on the table, with the events that led to it (the store commits both at once). */
function show(hand: GameObject[], others: GameObject[] = [], waitingFor: WaitingFor = priority, turn = 2, events: GameEvent[] = []) {
  const objects: Record<number, GameObject> = { 50: obj(50, "Steam Vents", "Battlefield") };
  for (const card of [...hand, ...others]) objects[card.id] = card;
  const state = buildGameState({
    turn_number: turn,
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: hand.map((c) => c.id), library: [60, 61, 62] })],
    objects: { ...objects, 60: obj(60, "x", "Library", false), 61: obj(61, "x", "Library", false), 62: obj(62, "x", "Library", false) },
    waiting_for: waitingFor,
  });
  act(() => {
    useGameStore.setState({ gameMode: "online", gameId: "g1", gameState: state, waitingFor, legalActions: [], events });
  });
  return state;
}

function Harness() {
  useReadTracking({ opponent: 1, me: 0, active: (p) => (p === 0 ? "You" : "Ana"), enabled: true });
  return <ReadRail opponent={1} me={0} oppName="Ana" height={900} />;
}

beforeEach(async () => {
  localStorage.clear();
  useReadStore.setState({ key: null, open: true, game: 1, games: {} });
  useTableStore.getState().reset();
  useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
  await setCachedFeed(TEAM_DECKS_FEED_ID, {
    id: TEAM_DECKS_FEED_ID,
    name: "Team",
    version: 1,
    updated: "",
    decks: [
      { name: "Mono-Green Landfall", colors: [], main: [{ name: "Forest", count: 20 }], sideboard: [] },
      {
        name: "Izzet Prowess",
        colors: [],
        main: [
          { name: "Elusive Otter // Grove's Bounty", count: 4 },
          { name: "Opt", count: 3 },
          { name: "Wild Ride", count: 4 },
          { name: "Steam Vents", count: 4 },
          { name: "Spirebluff Canal", count: 4 },
        ],
        sideboard: [],
      },
    ],
  });
});
afterEach(() => cleanup());

const hidden = (id: ObjectId) => obj(id, "x", "Hand", false);

describe("read panel", () => {
  it("reads against the list that holds what they have shown, and keeps a ruled-out card's reason", async () => {
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    expect(await screen.findByText("Izzet Prowess")).toBeTruthy();
    expect(await screen.findByText("Lands")).toBeTruthy();

    fireEvent.click(screen.getByText("Spirebluff Canal"));
    const why = screen.getByLabelText("Why Spirebluff Canal");
    fireEvent.change(why, { target: { value: "shocked Vents for Otter" } });
    fireEvent.keyDown(why, { key: "Enter" });
    expect(screen.getByText("shocked Vents for Otter")).toBeTruthy();
    const read = useReadStore.getState().games[1];
    expect(read.marks["spirebluff canal"]).toMatchObject({ mark: "out", turn: 2, why: "shocked Vents for Otter" });
  });

  it("reads against the bot's own list in a bot game with open lists", async () => {
    saveActiveGame({ id: "g1", mode: "ai", difficulty: "Medium", aiSeats: [{ difficulty: "Medium+read=standard", deckId: null, deckName: "Mono-Green Landfall" }] });
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    expect(await screen.findByText("Mono-Green Landfall")).toBeTruthy();
  });

  it("keeps guessing when the bot's list is closed", async () => {
    saveActiveGame({ id: "g1", mode: "ai", difficulty: "Medium", aiSeats: [{ difficulty: "Medium+read=standard+lists=closed", deckId: null, deckName: "Mono-Green Landfall" }] });
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    expect(await screen.findByText("Izzet Prowess")).toBeTruthy();
  });

  it("ages a mark with their draws and checks it when Duress shows their hand", async () => {
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    await screen.findByText("Izzet Prowess");
    fireEvent.click(screen.getByText("Spirebluff Canal"));
    fireEvent.keyDown(screen.getByLabelText("Why Spirebluff Canal"), { key: "Escape" });
    fireEvent.click(screen.getByLabelText("Wild Ride is likely"));

    // They draw a card on their turn.
    show([hidden(1), hidden(2), hidden(3), hidden(4)], [], priority, 3, [
      { type: "CardDrawn", data: { player_id: 1, object_id: 0, nth_in_turn: 1, nth_in_step: 1 } },
    ]);
    expect(useReadStore.getState().games[1].draws).toBe(1);
    expect(screen.getAllByText("1 draw since")).toHaveLength(2);

    // Duress: their whole hand is shown to this seat.
    const duress = buildGameObject({ id: 70, card_id: 70, name: "Duress", zone: "Stack", owner: 0, controller: 0 });
    const reveal = {
      type: "RevealChoice",
      data: { player: 0, cards: [1], filter: null, hand_choice: { hand_owner: 1, source_id: 70, exposure: "Revealed" } },
    } as unknown as WaitingFor;
    show([obj(1, "Opt", "Hand"), obj(2, "Spirebluff Canal", "Hand"), obj(3, "Elusive Otter", "Hand"), obj(4, "Opt", "Hand")], [duress], reveal, 4);

    expect(await screen.findByText("Duress checked your read")).toBeTruthy();
    expect(screen.getByText("Has it now, 1 draw since your mark")).toBeTruthy();
    expect(screen.getByText("Not there")).toBeTruthy();
    const read = useReadStore.getState().games[1];
    expect(read.marks).toEqual({});
    expect(read.notes.at(-1)?.text).toContain("Duress: ");
    expect(read.slots).toEqual([]);
  });

  it("grades a ruled-out card they played before drawing again as theirs all along", async () => {
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    await screen.findByText("Izzet Prowess");
    fireEvent.click(screen.getByText("Spirebluff Canal"));
    fireEvent.keyDown(screen.getByLabelText("Why Spirebluff Canal"), { key: "Escape" });

    // They play Spirebluff Canal from their hand, with no draw in between.
    show([hidden(1), hidden(3)], [obj(2, "Spirebluff Canal", "Battlefield")], priority, 2, [
      { type: "ZoneChanged", data: { object_id: 2, from: "Hand", to: "Battlefield" } },
    ]);
    expect(useReadStore.getState().games[1].marks["spirebluff canal"].left).toBe(0);

    // A ruled-out Otter cast as its Adventure still counts as the Otter leaving their hand.
    fireEvent.click(screen.getByText("Elusive Otter"));
    fireEvent.keyDown(screen.getByLabelText("Why Elusive Otter"), { key: "Escape" });
    const bounty = {
      ...obj(3, "Grove's Bounty", "Stack"),
      back_face: { name: "Elusive Otter", power: 1, toughness: 1, card_types: { supertypes: [], core_types: ["Creature"], subtypes: [] }, mana_cost: { type: "NoCost" }, keywords: [], abilities: [], color: [] },
    } as unknown as GameObject;
    show([hidden(1)], [obj(2, "Spirebluff Canal", "Battlefield"), bounty], priority, 2, [
      { type: "ZoneChanged", data: { object_id: 3, from: "Hand", to: "Stack" } },
    ]);
    expect(useReadStore.getState().games[1].marks["elusive otter"].left).toBe(0);

    // Duress shows the rest: no Canal left, but the read was still wrong.
    const duress = buildGameObject({ id: 70, card_id: 70, name: "Duress", zone: "Stack", owner: 0, controller: 0 });
    const reveal = {
      type: "RevealChoice",
      data: { player: 0, cards: [1], filter: null, hand_choice: { hand_owner: 1, source_id: 70, exposure: "Revealed" } },
    } as unknown as WaitingFor;
    show([obj(1, "Opt", "Hand")], [obj(2, "Spirebluff Canal", "Battlefield"), obj(3, "Elusive Otter", "Exile"), duress], reveal, 3);
    expect(await screen.findByText("Duress checked your read")).toBeTruthy();
    expect(screen.getAllByText("They had it")).toHaveLength(2);
    expect(screen.queryByText("Right")).toBeNull();
  });

  it("shows their top card when this seat knows it", async () => {
    const state = show([hidden(1)]);
    act(() => {
      useGameStore.setState({
        gameState: { ...state, objects: { ...state.objects, 60: obj(60, "Wild Ride", "Library", true) } },
      });
    });
    render(<Harness />);
    expect(await screen.findByText("Top")).toBeTruthy();
    expect(screen.getByTitle("Wild Ride, their next draw")).toBeTruthy();
  });

  it("previews a row's card with the count-only odds", async () => {
    show([hidden(1), hidden(2), hidden(3)]);
    render(<Harness />);
    await screen.findByText("Izzet Prowess");
    const row = screen.getByText("Opt").closest(".tt-read-row")!;
    fireEvent.mouseEnter(row);
    const { peekName, peekNote } = useTableStore.getState();
    expect(peekName).toBe("Opt");
    // 3 copies, pool 3 library + 3 unknown in hand = 6, hand of 3.
    expect(peekNote[0]).toBe("By count alone, 95% they hold one.");
    expect(peekNote[1]).toBe("3 of 3 not seen yet.");
  });
});
