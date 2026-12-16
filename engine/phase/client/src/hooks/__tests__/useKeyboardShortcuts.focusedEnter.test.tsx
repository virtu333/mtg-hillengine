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

function seedPriority(decision: "Priority" | "DeclareBlockers" = "Priority") {
  const waitingFor = decision === "Priority"
    ? buildPriorityWaitingFor({ data: { player: 0 } })
    : { type: "DeclareBlockers" as const, data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } };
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
  afterEach(() => {
    cleanup();
    document.documentElement.removeAttribute("data-team-table");
  });

  it("leaves Enter to a card the player reached with the keyboard", () => {
    const { getByRole } = render(<Harness />);
    const card = getByRole("button", { name: "Watery Grave" });
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
      card.focus();
    });
    enter(card);
    expect(armed()).toBe(0);
  });

  it("still passes to end of turn after a click left focus on a card", () => {
    const { getByRole } = render(<Harness />);
    const card = getByRole("button", { name: "Watery Grave" });
    act(() => {
      card.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      card.focus();
    });
    enter(card);
    expect(armed()).toBe(1);
  });

  // Review 2026-12-15: a card detail closed with Esc hands focus back to its
  // card; that card is not the player's pick, so Enter still passes.
  it("still passes to end of turn when the app moved focus to a card after Esc", () => {
    const { getByRole } = render(<Harness />);
    const card = getByRole("button", { name: "Watery Grave" });
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
      card.blur();
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      card.focus();
    });
    enter(card);
    expect(armed()).toBe(1);
  });

  it("passes to end of turn once for a held Enter, not again on each repeat", () => {
    render(<Harness />);
    enter(window);
    enter(window, true);
    enter(window, true);
    expect(armed()).toBe(1);
  });

  it("on the team table, does not pass the turn while blocks are still open", () => {
    document.documentElement.setAttribute("data-team-table", "");
    seedPriority("DeclareBlockers");
    render(<Harness />);
    enter(window);
    expect(armed()).toBe(0);
  });

  // Hotkeys design (Dave, 2026-12-15): on the team table Enter only confirms
  // the main button; passing lives on Space (a held Space passes the turn).
  it("on the team table, never passes the turn from a priority window", () => {
    document.documentElement.setAttribute("data-team-table", "");
    render(<Harness />);
    enter(window);
    expect(armed()).toBe(0);
  });
});

describe("Space while paying by hand on the team table", () => {
  beforeEach(() => {
    dispatchActionMock.mockReset();
    seedPriority();
    const waitingFor = { type: "ManaPayment", data: { player: 0 } } as never;
    act(() => useGameStore.setState({ waitingFor }));
    document.documentElement.setAttribute("data-team-table", "");
  });
  afterEach(() => {
    cleanup();
    document.documentElement.removeAttribute("data-team-table");
  });

  function space(target: EventTarget): KeyboardEvent {
    const event = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    act(() => {
      target.dispatchEvent(event);
    });
    return event;
  }

  // Review 2026-12-15: a land clicked to tap it keeps focus, and Space
  // clicked it again, untapping it.
  it("does not click again a land the player tapped with the mouse", () => {
    const { getByRole } = render(<Harness />);
    const land = getByRole("button", { name: "Watery Grave" });
    act(() => {
      land.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
      land.focus();
    });
    expect(space(land).defaultPrevented).toBe(true);
    expect(dispatchActionMock).not.toHaveBeenCalled();
  });

  it("still lets Space click a control reached with the keyboard", () => {
    const { getByRole } = render(<Harness />);
    const land = getByRole("button", { name: "Watery Grave" });
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
      land.focus();
    });
    expect(space(land).defaultPrevented).toBe(false);
  });
});
