import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { OpeningPrompt } from "../OpeningPrompt.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

function card(id: number, name: string): GameObject {
  return buildGameObject({ id, card_id: id, zone: "Hand", name, timestamp: id });
}

function show(waitingFor: WaitingFor) {
  const objects = { 1: card(1, "Island"), 2: card(2, "Swamp"), 3: card(3, "Spell Snare") };
  const state = buildGameState({
    players: [buildPlayer({ id: 0, hand: [1, 2, 3] }), buildPlayer({ id: 1 })],
    objects,
    waiting_for: waitingFor,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

const props = { opponent: 1, opponentName: "Ana", hold: false };

describe("team table game start", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => cleanup());

  it("keeps the opening hand", () => {
    show({
      type: "MulliganDecision",
      data: { pending: [{ player: 0, mulligan_count: 0, phase: { type: "Declare" } }, { player: 1, mulligan_count: 0, phase: { type: "Declare" } }], free_first_mulligan: false },
    });
    render(<OpeningPrompt {...props} />);
    expect(screen.getByText("Opening hand")).toBeInTheDocument();
    expect(screen.queryByText(/Ana/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Keep" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
  });

  it("lets a double-click on Mulligan take one mulligan, not one for the next hand too", async () => {
    const declare = (count: number): WaitingFor => ({
      type: "MulliganDecision",
      data: { pending: [{ player: 0, mulligan_count: count, phase: { type: "Declare" } }], free_first_mulligan: false },
    });
    show(declare(0));
    render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Mulligan" }), { detail: 1 });
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    // The new hand arrives between the two clicks.
    await act(async () => show(declare(1)));
    fireEvent.click(screen.getByRole("button", { name: "Mulligan" }), { detail: 2 });
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    // A fresh click right after the hand changed is also too soon to be about it.
    fireEvent.click(screen.getByRole("button", { name: "Mulligan" }), { detail: 1 });
    expect(dispatchMock).toHaveBeenCalledTimes(1);
  });

  it("takes a Keep right after the opponent answers their own hand", async () => {
    const both = (opponentDone: boolean): WaitingFor => ({
      type: "MulliganDecision",
      data: {
        pending: [
          { player: 0, mulligan_count: 0, phase: { type: "Declare" } },
          ...(opponentDone ? [] : [{ player: 1, mulligan_count: 0, phase: { type: "Declare" } } as const]),
        ],
        free_first_mulligan: false,
      },
    });
    show(both(false));
    render(<OpeningPrompt {...props} />);
    await act(async () => show(both(true)));
    fireEvent.click(screen.getByRole("button", { name: "Keep" }), { detail: 1 });
    expect(dispatchMock).toHaveBeenCalledWith({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
  });

  it("puts the chosen card on the bottom", () => {
    show({
      type: "MulliganDecision",
      data: { pending: [{ player: 0, mulligan_count: 1, phase: { type: "BottomCards", count: 1, then: { type: "Keep" } } }], free_first_mulligan: false },
    });
    render(<OpeningPrompt {...props} />);
    expect(screen.getByRole("button", { name: "Done" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Spell Snare" }));
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [3] } });
  });

  it("lets the chooser draw first by naming the opponent", () => {
    show({ type: "ChooseStartingPlayer", data: { player: 0, candidates: [0, 1] } });
    render(<OpeningPrompt {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Draw first" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "ChooseStartingPlayer", data: { player: 1 } });
  });

  it("waits for the roll before showing anything", () => {
    show({ type: "ChooseStartingPlayer", data: { player: 0, candidates: [0, 1] } });
    const { container } = render(<OpeningPrompt {...props} hold />);
    expect(container).toBeEmptyDOMElement();
  });
});
