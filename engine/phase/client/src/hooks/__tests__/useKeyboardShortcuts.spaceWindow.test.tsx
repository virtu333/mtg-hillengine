import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction, WaitingFor } from "../../adapter/types";
import { PROMPT_SETTLE_MS } from "../../components/teamtable/promptClick";
import { useGameStore } from "../../stores/gameStore";
import { useMultiplayerStore } from "../../stores/multiplayerStore";
import { buildGameState, buildPlayers } from "../../test/factories/gameStateFactory";
import { useKeyboardShortcuts } from "../useKeyboardShortcuts";

const dispatchActionMock = vi.hoisted(() => vi.fn<(action: GameAction) => Promise<void>>());
vi.mock("../../game/dispatch", () => ({ dispatchAction: dispatchActionMock }));

function KeyboardHarness() {
  useKeyboardShortcuts();
  return null;
}

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

/** Priority for seat 0 with `spells` on the stack (newest last), in `phase`. */
function seed(spells: number[], phase = "PreCombatMain") {
  act(() => {
    useGameStore.setState({
      gameMode: "online",
      gameState: buildGameState({
        players: buildPlayers([0, 1]),
        waiting_for: priority,
        phase,
        stack: spells.map((id) => ({ id, source_id: id, controller: 1, kind: { type: "Spell", data: { card_id: id } } })),
      } as never),
      waitingFor: { ...priority } as WaitingFor,
    });
    useMultiplayerStore.setState({ activePlayerId: 0, isSpectator: false });
  });
}

/** A tap: on the team table Space passes when it is let go. */
function space() {
  act(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: " ", cancelable: true }));
    window.dispatchEvent(new KeyboardEvent("keyup", { key: " ", cancelable: true }));
  });
}

let now = 10_000;

describe("Space on the team table answers one priority window", () => {
  beforeEach(() => {
    now = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    document.documentElement.setAttribute("data-team-table", "");
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    dispatchActionMock.mockReset();
    document.documentElement.removeAttribute("data-team-table");
  });

  // Bug-hunt follow-up: two quick Space presses under one Resolve also passed
  // on the next spell the opponent cast in response.
  it("ignores a press that lands just after a new spell opened a new window", () => {
    seed([7]);
    render(<KeyboardHarness />);
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(1);

    seed([7, 8]);
    now += 120;
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(1);

    now += PROMPT_SETTLE_MS;
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(2);
  });

  // Outside review 2026-12-15: main 1 to main 2 with an empty stack shows the
  // same prompt and stack; two Space presses 120 ms apart passed both mains.
  it("ignores a press that lands just after the next step opened with the same prompt", () => {
    seed([]);
    render(<KeyboardHarness />);
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(1);

    seed([], "PostCombatMain");
    now += 120;
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(1);

    now += PROMPT_SETTLE_MS;
    space();
    expect(dispatchActionMock).toHaveBeenCalledTimes(2);
  });

  it("does not restart the wait when an update repeats the same window", () => {
    seed([7]);
    render(<KeyboardHarness />);
    now += 50;
    seed([7]);
    space();
    expect(dispatchActionMock).toHaveBeenCalledWith({ type: "PassPriority" });
  });
});
