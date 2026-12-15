import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction } from "../../adapter/types";
import { useGameStore } from "../../stores/gameStore";
import { useMultiplayerStore } from "../../stores/multiplayerStore";
import { buildGameState, buildPlayers, buildPriorityWaitingFor } from "../../test/factories/gameStateFactory";
import { useKeyboardShortcuts } from "../useKeyboardShortcuts";

const dispatchActionMock = vi.hoisted(() => vi.fn<(action: GameAction) => Promise<void>>());
vi.mock("../../game/dispatch", () => ({ dispatchAction: dispatchActionMock }));

function Harness() {
  useKeyboardShortcuts();
  return <button type="button">Watery Grave</button>;
}

function seedPriority() {
  const waitingFor = buildPriorityWaitingFor({ data: { player: 0 } });
  const gameState = buildGameState({
    players: buildPlayers([0, 1]),
    seat_order: [0, 1],
    active_player: 0,
    priority_player: 0,
    waiting_for: waitingFor as never,
    auto_pass: {},
    stack: [],
    derived: {},
  } as never);
  act(() => {
    useGameStore.setState({ gameMode: "online", gameState, waitingFor: waitingFor as never, stateHistory: [] });
    useMultiplayerStore.setState({ activePlayerId: 0, isSpectator: false });
  });
}

function enter(target: EventTarget, repeat = false): void {
  act(() => {
    target.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat, bubbles: true, cancelable: true }));
  });
}

const armed = () => dispatchActionMock.mock.calls.filter(([a]) => a.type === "SetAutoPass").length;

describe("Enter on the table", () => {
  beforeEach(() => {
    dispatchActionMock.mockReset();
    dispatchActionMock.mockResolvedValue(undefined);
    seedPriority();
  });
  afterEach(() => cleanup());

  it("leaves Enter to a card the player reached with the keyboard", () => {
    const { getByRole } = render(<Harness />);
    const card = getByRole("button", { name: "Watery Grave" });
    card.focus();
    enter(card);
    expect(armed()).toBe(0);
  });

  it("passes to end of turn once for a held Enter, not again on each repeat", () => {
    render(<Harness />);
    enter(window);
    enter(window, true);
    enter(window, true);
    expect(armed()).toBe(1);
  });
});
