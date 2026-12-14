import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { LibraryPrompt } from "../LibraryPrompt.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

vi.mock("../../../config/teamTable.ts", () => ({
  tableOwnsPrompt: (w: { type: string } | null | undefined) => w?.type === "ScryChoice" || w?.type === "SurveilChoice",
}));

function card(id: number, name: string): GameObject {
  return buildGameObject({ id, card_id: id, zone: "Library", name, timestamp: id });
}

function show(waitingFor: WaitingFor) {
  const objects = { 1: card(1, "Island"), 2: card(2, "Tishana's Tidebinder"), 3: card(3, "Swamp") };
  const state = buildGameState({
    players: [buildPlayer({ id: 0, library: [1, 2, 3] }), buildPlayer({ id: 1 })],
    objects,
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
}

describe("team table scry and surveil", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => cleanup());

  it("keeps every card on top in the shown order by default", () => {
    show({ type: "ScryChoice", data: { player: 0, cards: [1, 2] } });
    render(<LibraryPrompt />);
    expect(screen.getByText("Scry 2")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [1, 2] } });
  });

  it("sends only the kept cards, after reordering", () => {
    show({ type: "SurveilChoice", data: { player: 0, cards: [1, 2, 3] } });
    render(<LibraryPrompt />);
    // Island to the graveyard, then Swamp above Tidebinder.
    const island = screen.getByRole("group", { name: "Island: where it goes" });
    fireEvent.click(island.querySelectorAll("button")[1]);
    fireEvent.click(screen.getByRole("button", { name: "Move Swamp up" }));
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [3, 2] } });
  });

  it("draws nothing for a prompt the table doesn't own", () => {
    show({ type: "SearchChoice", data: { player: 0, cards: [1], count: 1 } } as WaitingFor);
    const { container } = render(<LibraryPrompt />);
    expect(container).toBeEmptyDOMElement();
  });
});
