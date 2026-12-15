import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, ObjectId, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { setFullControl } from "../ActionCorner.tsx";
import { BattlefieldSide, type GhostMemory, orderLandPiles, placeGhostSlots } from "../Battlefield.tsx";
import { Plate } from "../Plates.tsx";
import { movedTooRecently, SETTLE_MS, type SettleMemory, stampMoves } from "../settle.ts";
import { TableCard } from "../TableCard.tsx";
import { swapsAgainst } from "../TableSideboard.tsx";

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(() => Promise.resolve()),
}));

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

function show(extra: Parameters<typeof buildGameState>[0] = {}) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: priority,
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: priority, legalActions: [] });
}

let now = 10_000;

describe("team table: clicks on cards that move", () => {
  beforeEach(() => {
    now = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
    show();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("stamps a card when its place changes, and only then", () => {
    const memory: SettleMemory = { x: new Map(), movedAt: new Map() };
    stampMoves(memory, [{ key: "a", x: 0 }, { key: "b", x: 100 }], 1000);
    // A card is played from the middle of the hand: the one after it slides over.
    stampMoves(memory, [{ key: "b", x: 0 }], 2000);
    expect(memory.movedAt.get("b")).toBe(2000);
    expect(memory.movedAt.has("a")).toBe(false);
    stampMoves(memory, [{ key: "b", x: 0 }], 3000);
    expect(memory.movedAt.get("b")).toBe(2000);
    expect(movedTooRecently(2000, 2000 + SETTLE_MS - 1)).toBe(true);
    expect(movedTooRecently(2000, 2000 + SETTLE_MS)).toBe(false);
    expect(movedTooRecently(undefined, 0)).toBe(false);
  });

  it("drops a press on a card that slid under the pointer just before it", () => {
    const onClick = vi.fn();
    const card = buildGameObject({ id: 5, name: "Opt", zone: "Hand" });
    render(<TableCard obj={card} size="hd" bare movedAt={now - 50} onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Opt" });
    fireEvent.pointerDown(button);
    fireEvent.click(button, { detail: 1 });
    expect(onClick).not.toHaveBeenCalled();
    expect(button.classList.contains("tt-nope")).toBe(true);
  });

  it("takes a press on a card that has been still for a moment", () => {
    const onClick = vi.fn();
    const card = buildGameObject({ id: 5, name: "Opt", zone: "Hand" });
    render(<TableCard obj={card} size="hd" bare movedAt={now - SETTLE_MS - 1} onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Opt" });
    fireEvent.pointerDown(button);
    fireEvent.click(button, { detail: 1 });
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("drops a press on the hover strip below a raised hand card", () => {
    // The strip is the card's ::after: it keeps the card raised while the
    // pointer travels down, but a click on it must not play the card.
    const onClick = vi.fn();
    const card = buildGameObject({ id: 5, name: "Opt", zone: "Hand" });
    render(<TableCard obj={card} size="hd" bare movedAt={now - SETTLE_MS - 1} onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Opt" });
    vi.spyOn(button, "getBoundingClientRect").mockReturnValue({ left: 100, right: 200, top: 300, bottom: 440, x: 100, y: 300, width: 100, height: 140, toJSON: () => ({}) });
    fireEvent.pointerDown(button, { clientX: 150, clientY: 500 });
    fireEvent.click(button, { detail: 1, clientX: 150, clientY: 500 });
    expect(onClick).not.toHaveBeenCalled();
    fireEvent.pointerDown(button, { clientX: 150, clientY: 400 });
    fireEvent.click(button, { detail: 1, clientX: 150, clientY: 400 });
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("takes a click on a badge that sits past the card's edge", () => {
    const onClick = vi.fn();
    const land = buildGameObject({ id: 9, name: "Island", zone: "Battlefield" });
    render(<TableCard obj={land} size="sm" count={3} repeatable onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Island" });
    vi.spyOn(button, "getBoundingClientRect").mockReturnValue({ left: 100, right: 200, top: 300, bottom: 440, x: 100, y: 300, width: 100, height: 140, toJSON: () => ({}) });
    const badge = screen.getByText("×3");
    fireEvent.pointerDown(badge, { clientX: 205, clientY: 295 });
    fireEvent.click(badge, { detail: 1, clientX: 205, clientY: 295 });
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("drops a click when the prompt changed between press and release", () => {
    const onClick = vi.fn();
    const card = buildGameObject({ id: 5, name: "Opt", zone: "Hand" });
    render(<TableCard obj={card} size="hd" bare onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Opt" });
    fireEvent.pointerDown(button);
    useGameStore.setState({ waitingFor: { type: "Priority", data: { player: 1 } } as unknown as WaitingFor });
    fireEvent.click(button, { detail: 1 });
    expect(onClick).not.toHaveBeenCalled();
  });

  it("lets a land pile take three quick clicks on one spot", () => {
    const onClick = vi.fn();
    const land = buildGameObject({ id: 9, name: "Island", zone: "Battlefield" });
    render(<TableCard obj={land} size="sm" count={3} repeatable onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Island" });
    for (const detail of [1, 2, 3]) {
      fireEvent.pointerDown(button);
      fireEvent.click(button, { detail });
    }
    expect(onClick).toHaveBeenCalledTimes(3);
  });

  it("still takes only the first click of a double click on a single card", () => {
    const onClick = vi.fn();
    const card = buildGameObject({ id: 5, name: "Opt", zone: "Hand" });
    render(<TableCard obj={card} size="hd" bare onClick={onClick} />);
    const button = screen.getByRole("button", { name: "Opt" });
    fireEvent.pointerDown(button);
    fireEvent.click(button, { detail: 1 });
    fireEvent.pointerDown(button);
    fireEvent.click(button, { detail: 2 });
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("keeps the untapped pile in its place when one land of it is tapped", () => {
    const piles = [
      { name: "Island", tapped: true },
      { name: "Island", tapped: false },
      { name: "Swamp", tapped: false },
    ];
    expect(orderLandPiles(piles)).toEqual([
      { name: "Island", tapped: false },
      { name: "Island", tapped: true },
      { name: "Swamp", tapped: false },
    ]);
  });
});

describe("team table: ghost slots", () => {
  afterEach(() => {
    cleanup();
    useGameStore.setState({ gameState: null, waitingFor: null, gameId: null });
  });
  const bear = (id: ObjectId) => buildGameObject({ id, name: `Bear ${id}`, zone: "Battlefield" }) as GameObject;
  const kinds = (slots: ReturnType<typeof placeGhostSlots>) => slots.map((s) => `${s.kind}:${s.obj.id}`);

  it("leaves an outline where a permanent died, until the turn ends", () => {
    const memory: GhostMemory = { turnKey: "1:3", order: [], seen: new Map() };
    placeGhostSlots(memory, [bear(1), bear(2), bear(3)], new Set([1, 2, 3]), "1:3");
    expect(kinds(placeGhostSlots(memory, [bear(1), bear(3)], new Set([1, 3]), "1:3"))).toEqual(["card:1", "ghost:2", "card:3"]);
    expect(kinds(placeGhostSlots(memory, [bear(1), bear(3)], new Set([1, 3]), "1:4"))).toEqual(["card:1", "card:3"]);
  });

  it("puts a permanent that comes back this turn into its own spot", () => {
    const memory: GhostMemory = { turnKey: "1:3", order: [], seen: new Map() };
    placeGhostSlots(memory, [bear(1), bear(2), bear(3)], new Set([1, 2, 3]), "1:3");
    placeGhostSlots(memory, [bear(1), bear(3)], new Set([1, 3]), "1:3");
    // Flickered: same id, back on the battlefield.
    expect(kinds(placeGhostSlots(memory, [bear(1), bear(3), bear(2)], new Set([1, 2, 3]), "1:3"))).toEqual(["card:1", "card:2", "card:3"]);
  });

  // E2E bo3 "game 1's permanents leave no outlines": the engine counts game 2
  // as soon as game 1 ends, while game 1's permanents are still on the board.
  it("leaves no outlines of the last game's permanents on the next game's board", () => {
    const creature = (id: ObjectId, controller: number) =>
      buildGameObject({
        id,
        name: `Bear ${id}`,
        zone: "Battlefield",
        controller,
        owner: controller,
        card_types: { supertypes: [], core_types: ["Creature"], subtypes: [] },
      }) as GameObject;
    const board = [creature(1, 0), creature(2, 0)];
    const at = (game: number, phase: "InGame" | "BetweenGames", onBoard: GameObject[], turn: number) => {
      const waitingFor = (phase === "BetweenGames"
        ? { type: "BetweenGamesSideboard", data: { pending: [], game_number: game, score: { p0_wins: 0, p1_wins: 1, draws: 0 } } }
        : { type: "Priority", data: { player: 0 } }) as unknown as WaitingFor;
      useGameStore.setState({
        gameMode: "online",
        gameId: "bo3",
        gameState: buildGameState({
          players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
          waiting_for: waitingFor,
          objects: Object.fromEntries(onBoard.map((o) => [o.id, o])),
          battlefield: onBoard.map((o) => o.id),
          turn_number: turn,
          game_number: game,
          match_phase: phase,
        } as Parameters<typeof buildGameState>[0]),
        waitingFor,
        legalActions: [],
      });
    };
    at(1, "InGame", board, 7);
    const { container } = render(<BattlefieldSide playerId={0} near stageWidth={1600} sideInset={200} />);
    expect(container.querySelectorAll(".tt-ghost")).toHaveLength(0);
    act(() => at(2, "BetweenGames", board, 7));
    act(() => at(2, "InGame", [], 1));
    expect(container.querySelectorAll(".tt-ghost")).toHaveLength(0);
    // A permanent that dies in the new game still leaves its outline.
    const bear = creature(10, 0);
    act(() => at(2, "InGame", [bear, creature(11, 0)], 3));
    act(() => at(2, "InGame", [creature(11, 0)], 3));
    expect(container.querySelectorAll(".tt-ghost")).toHaveLength(1);
  });

  it("leaves no outline for a permanent that only left the row", () => {
    const memory: GhostMemory = { turnKey: "1:3", order: [], seen: new Map() };
    placeGhostSlots(memory, [bear(1), bear(2)], new Set([1, 2]), "1:3");
    // An Equipment that became attached is still on the battlefield.
    expect(kinds(placeGhostSlots(memory, [bear(1)], new Set([1, 2]), "1:3"))).toEqual(["card:1"]);
  });
});

describe("team table: sideboard changes", () => {
  it("lists cards in and out against game 1, by mana value", () => {
    const base = new Map([["Cut Down", 4], ["Duress", 0], ["Island", 10], ["Sheoldred", 2]]);
    const now = new Map([["Cut Down", 2], ["Duress", 2], ["Island", 10], ["Sheoldred", 1], ["Negate", 1]]);
    const info = new Map([
      ["Duress", { cmc: 1, type_line: "Sorcery" }],
      ["Negate", { cmc: 2, type_line: "Instant" }],
      ["Cut Down", { cmc: 1, type_line: "Instant" }],
      ["Sheoldred", { cmc: 4, type_line: "Legendary Creature" }],
    ]) as unknown as Parameters<typeof swapsAgainst>[2];
    const { ins, outs, nIn, nOut } = swapsAgainst(base, now, info);
    expect(ins).toEqual([{ name: "Duress", n: 2 }, { name: "Negate", n: 1 }]);
    expect(outs).toEqual([{ name: "Cut Down", n: 2 }, { name: "Sheoldred", n: 1 }]);
    expect([nIn, nOut]).toEqual([3, 3]);
  });
});

describe("team table: player state and full control", () => {
  afterEach(() => {
    cleanup();
    sessionStorage.clear();
  });

  it("shows speed, monarch and initiative on the plate", () => {
    show({
      players: [buildPlayer({ id: 0, speed: 2 }), buildPlayer({ id: 1 })],
      monarch: 0,
      initiative: 0,
    } as Parameters<typeof buildGameState>[0]);
    render(<Plate playerId={0} name="Dana" sub="" top={0} near hasPriority={false} />);
    expect(screen.getByText(/speed 2 · monarch · initiative/)).toBeTruthy();
  });

  it("gives back the passing mode it replaced, kept where a reload mid-turn finds it", () => {
    usePreferencesStore.getState().setPriorityPassingMode("SkipLowUseWindows");
    const own = usePreferencesStore.getState().priorityPassingMode;
    expect(own).toBe("SkipLowUseWindows");
    setFullControl(true);
    expect(usePreferencesStore.getState().priorityPassingMode).toBe("FullControl");
    // Nothing kept in the module: a reload or a new tab finds the mode in local storage.
    expect(JSON.parse(localStorage.getItem("hill-table-mode-before-full-control") ?? "{}").mode).toBe("SkipLowUseWindows");
    setFullControl(false);
    expect(usePreferencesStore.getState().priorityPassingMode).toBe(own);
  });
});
