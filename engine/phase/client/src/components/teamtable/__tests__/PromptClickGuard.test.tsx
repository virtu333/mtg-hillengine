import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameState, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { LibraryPrompt } from "../LibraryPrompt.tsx";
import { SearchPrompt } from "../SearchPrompt.tsx";
import { Plate } from "../Plates.tsx";
import { StackColumn } from "../StackColumn.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());
vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));
vi.mock("../../../config/teamTable.ts", async (orig) => ({
  ...(await orig<Record<string, unknown>>()),
  tableOwnsPrompt: () => true,
}));

function lib(id: number, name: string) {
  return buildGameObject({ id, card_id: id, zone: "Library", name, timestamp: id });
}
function show(waitingFor: WaitingFor, extra: Partial<GameState> = {}) {
  const objects = { 1: lib(1, "Island"), 2: lib(2, "Swamp"), 3: lib(3, "Forest"), 4: lib(4, "Plains"), ...(extra.objects ?? {}) };
  const state = buildGameState({
    players: [buildPlayer({ id: 0, library: [1, 2, 3, 4] }), buildPlayer({ id: 1 })],
    ...extra,
    objects,
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}
const dbl1 = { detail: 1 };
const dbl2 = { detail: 2 };

let now = 10_000;

describe("a click carried over from the previous prompt is dropped", () => {
  beforeEach(() => {
    now = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("scry: a double-click on Done does not also answer the next scry", async () => {
    show({ type: "ScryChoice", data: { player: 0, cards: [1] } });
    render(<LibraryPrompt />);
    // put Island on the bottom, then Done
    fireEvent.click(screen.getByRole("group", { name: "Island: where it goes" }).querySelectorAll("button")[1]);
    fireEvent.click(screen.getByRole("button", { name: "Done" }), dbl1);
    await act(async () => {
      await Promise.resolve();
      show({ type: "ScryChoice", data: { player: 0, cards: [2] } }); // a second scry trigger
    });
    now += 90;
    fireEvent.click(screen.getByRole("button", { name: "Done" }), dbl2);
    expect(dispatchMock.mock.calls).toEqual([[{ type: "SelectCards", data: { cards: [] } }]]);
    // A separate click once the new scry has settled answers it.
    now += 60;
    fireEvent.click(screen.getByRole("button", { name: "Done" }), dbl1);
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    now += 400;
    fireEvent.click(screen.getByRole("button", { name: "Done" }), dbl1);
    expect(dispatchMock).toHaveBeenLastCalledWith({ type: "SelectCards", data: { cards: [2] } });
  });

  it("search: a double-click on Done does not find nothing in the next search", async () => {
    show({ type: "SearchChoice", data: { player: 0, cards: [1, 2], count: 1, up_to: true } } as unknown as WaitingFor);
    render(<SearchPrompt />);
    fireEvent.click(screen.getByRole("button", { name: "Island" }));
    fireEvent.click(screen.getByRole("button", { name: "Done" }), dbl1);
    await act(async () => {
      await Promise.resolve();
      show({ type: "SearchChoice", data: { player: 0, cards: [3, 4], count: 1, up_to: true } } as unknown as WaitingFor);
    });
    now += 90;
    fireEvent.click(screen.getByRole("button", { name: "Find nothing" }), dbl2);
    expect(dispatchMock).toHaveBeenCalledTimes(1);
  });

  it("player target: a double-click does not also choose the player for the next target", () => {
    const tgt = (slot: number) => ({
      type: "TargetSelection",
      data: { player: 0, target_slots: [], selection: { current_slot: slot, current_legal_targets: [{ Player: 1 }] } },
    }) as unknown as WaitingFor;
    show(tgt(0));
    render(<Plate playerId={1} name="Ana" sub="" top={0} near={false} hasPriority={false} />);
    fireEvent.click(screen.getByRole("button", { name: "Target Ana" }), dbl1);
    act(() => show(tgt(1)));
    now += 90;
    fireEvent.click(screen.getByRole("button", { name: "Target Ana" }), dbl2);
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    now += 500;
    fireEvent.click(screen.getByRole("button", { name: "Target Ana" }), dbl1);
    expect(dispatchMock).toHaveBeenCalledTimes(2);
  });

  it("stack ability target: a double-click does not also answer the next prompt", () => {
    const src = buildGameObject({ id: 7, card_id: 7, zone: "Battlefield", name: "Thing", controller: 1, owner: 1 });
    const stack = [
      { id: 20, source_id: 7, controller: 1, kind: { type: "TriggeredAbility", data: { source_id: 7 } } },
    ] as unknown as GameState["stack"];
    const tgt = (slot: number) => ({
      type: "TargetSelection",
      data: { player: 0, target_slots: [], selection: { current_slot: slot, current_legal_targets: [{ Object: 20 }] } },
    }) as unknown as WaitingFor;
    show(tgt(0), { objects: { 7: src } as GameState["objects"], stack });
    const { container } = render(<StackColumn top={150} near={0} nameOf={(p) => (p === 0 ? "You" : "Ana")} />);
    fireEvent.click(container.querySelector(".tt-tgt")!, dbl1);
    act(() => show(tgt(1), { objects: { 7: src } as GameState["objects"], stack }));
    now += 90;
    fireEvent.click(container.querySelector(".tt-tgt")!, dbl2);
    expect(dispatchMock).toHaveBeenCalledTimes(1);
  });

  it("search: each click of a double-click takes another copy when the search asks for two", () => {
    const objects = { 5: lib(5, "Forest"), 6: lib(6, "Forest") } as GameState["objects"];
    show({ type: "SearchChoice", data: { player: 0, cards: [5, 6], count: 2 } } as unknown as WaitingFor, { objects });
    render(<SearchPrompt />);
    const forest = screen.getByRole("button", { name: "Forest" });
    fireEvent.pointerDown(forest);
    fireEvent.click(forest, dbl1);
    fireEvent.pointerDown(forest);
    fireEvent.click(forest, dbl2);
    expect(screen.getByText("2 picked")).toBeInTheDocument();
  });
});
