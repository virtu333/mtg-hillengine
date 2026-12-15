import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction, WaitingFor } from "../../adapter/types";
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

function seed(waitingFor: WaitingFor) {
  act(() => {
    useGameStore.setState({
      gameMode: "online",
      gameState: buildGameState({ players: buildPlayers([0, 1]), waiting_for: waitingFor, stack: [] } as never),
      waitingFor,
    });
    useMultiplayerStore.setState({ activePlayerId: 0, isSpectator: false });
  });
}

/** Presses Space on a focused button, as a browser would if nothing claims it. */
function spaceOnFocusedButton(main: boolean): { prevented: boolean; clicked: boolean } {
  const button = document.createElement("button");
  if (main) button.setAttribute("data-main-button", "");
  let clicked = false;
  button.addEventListener("click", () => { clicked = true; });
  document.body.appendChild(button);
  button.focus();
  const event = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
  act(() => { button.dispatchEvent(event); });
  if (!event.defaultPrevented) button.click();
  button.remove();
  return { prevented: event.defaultPrevented, clicked };
}

describe("Space during a combat declaration on the team table", () => {
  beforeEach(() => document.documentElement.setAttribute("data-team-table", ""));
  afterEach(() => {
    cleanup();
    dispatchActionMock.mockReset();
    document.documentElement.removeAttribute("data-team-table");
  });

  // Review of the one-click "No blocks": the main button keeps focus from the
  // Pass click, and Space (the pass key) would press it and send no blocks.
  it.each([
    ["DeclareBlockers", { type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } }],
    ["DeclareAttackers", { type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3] } }],
  ])("does not press the focused main button at %s", (_name, waitingFor) => {
    render(<KeyboardHarness />);
    seed(waitingFor as unknown as WaitingFor);
    const { prevented, clicked } = spaceOnFocusedButton(true);
    expect(prevented).toBe(true);
    expect(clicked).toBe(false);
    expect(dispatchActionMock).not.toHaveBeenCalled();
  });

  it("still lets Space click a focused card during a declaration", () => {
    render(<KeyboardHarness />);
    seed({ type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3] } } as unknown as WaitingFor);
    expect(spaceOnFocusedButton(false)).toEqual({ prevented: false, clicked: true });
  });
});
