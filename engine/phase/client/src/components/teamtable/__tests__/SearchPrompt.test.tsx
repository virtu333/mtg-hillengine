import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { SearchPrompt } from "../SearchPrompt.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

vi.mock("../../../config/teamTable.ts", () => ({
  tableOwnsPrompt: (w: { type: string } | null | undefined) => w?.type === "SearchChoice",
}));

function card(id: number, name: string): GameObject {
  return buildGameObject({ id, card_id: id, zone: "Library", name, timestamp: id });
}

function show(waitingFor: WaitingFor) {
  const objects = { 1: card(1, "Forest"), 2: card(2, "Forest"), 3: card(3, "Island"), 4: card(4, "Llanowar Elves") };
  const state = buildGameState({
    players: [buildPlayer({ id: 0, library: [1, 2, 3, 4] }), buildPlayer({ id: 1 })],
    objects,
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
}

describe("team table library search", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => cleanup());

  it("stacks copies by name and sends the picked copy", () => {
    show({ type: "SearchChoice", data: { player: 0, cards: [1, 2, 3], count: 1 } });
    render(<SearchPrompt />);
    expect(screen.getAllByRole("button", { name: "Forest" })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Done" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Forest" }));
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [1] } });
  });

  it("takes two copies of the same card when the search asks for two", () => {
    show({ type: "SearchChoice", data: { player: 0, cards: [1, 2, 3], count: 2 } });
    render(<SearchPrompt />);
    const forest = screen.getByRole("button", { name: "Forest" });
    fireEvent.click(forest);
    fireEvent.click(forest);
    expect(screen.getByText("2 picked")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [1, 2] } });
  });

  it("offers Find nothing when the search may come up empty", () => {
    show({ type: "SearchChoice", data: { player: 0, cards: [1, 2], count: 1, up_to: true } });
    render(<SearchPrompt />);
    fireEvent.click(screen.getByRole("button", { name: "Find nothing" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [] } });
  });
});
