import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction } from "../../adapter/types";
import { useTableStore } from "../../components/teamtable/tableStore";
import { useGameStore } from "../../stores/gameStore";
import { useMultiplayerStore } from "../../stores/multiplayerStore";
import { buildGameState, buildPlayers, buildPriorityWaitingFor } from "../../test/factories/gameStateFactory";
import { useKeyboardShortcuts } from "../useKeyboardShortcuts";

const dispatchActionMock = vi.hoisted(() => vi.fn<(action: GameAction) => Promise<void>>());
vi.mock("../../game/dispatch", () => ({ dispatchAction: dispatchActionMock }));

type Panel = "settings" | "report" | "more" | "menu";

/** The table with one of its sheets or menus drawn, as the table draws them: a dialog or a menu with buttons. */
function Harness({ panel }: { panel: Panel }) {
  useKeyboardShortcuts();
  const menu = panel === "more" || panel === "menu";
  return (
    <div className="tt-menu" role={menu ? "menu" : "dialog"} aria-label={panel}>
      <button type="button" role={menu ? "menuitem" : undefined}>Send</button>
    </div>
  );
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

function press(target: EventTarget, key: string): KeyboardEvent {
  const down = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => {
    target.dispatchEvent(down);
    target.dispatchEvent(new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true }));
  });
  return down;
}

describe("game keys behind the table's sheets and menus", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    dispatchActionMock.mockReset();
    dispatchActionMock.mockResolvedValue(undefined);
    document.documentElement.setAttribute("data-team-table", "");
    seedPriority();
    // Past the settle wait that ignores presses right after a window opens.
    act(() => { vi.advanceTimersByTime(2_000); });
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    useTableStore.getState().reset();
    document.documentElement.removeAttribute("data-team-table");
  });

  for (const panel of ["settings", "report", "more", "menu"] as const) {
    it(`${panel}: Space, Enter and F on the page do nothing while it is open`, () => {
      render(<Harness panel={panel} />);
      act(() => useTableStore.getState().setOpenPanel(panel));
      for (const key of [" ", "Enter", "f", "z", "h"]) press(document.body, key);
      act(() => { vi.advanceTimersByTime(2_000); });
      expect(dispatchActionMock).not.toHaveBeenCalled();
    });

    it(`${panel}: a Space already going down when it opens does not pass on release`, () => {
      render(<Harness panel={panel} />);
      const down = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
      act(() => { document.body.dispatchEvent(down); });
      act(() => useTableStore.getState().setOpenPanel(panel));
      act(() => { document.body.dispatchEvent(new KeyboardEvent("keyup", { key: " ", bubbles: true, cancelable: true })); });
      act(() => { vi.advanceTimersByTime(2_000); });
      expect(dispatchActionMock).not.toHaveBeenCalled();
    });

    it(`${panel}: a button in it still answers Enter and Space`, () => {
      const { getByRole } = render(<Harness panel={panel} />);
      act(() => useTableStore.getState().setOpenPanel(panel));
      const send = getByRole(panel === "more" || panel === "menu" ? "menuitem" : "button", { name: "Send" });
      expect(press(send, "Enter").defaultPrevented).toBe(false);
      expect(press(send, " ").defaultPrevented).toBe(false);
      expect(dispatchActionMock).not.toHaveBeenCalled();
    });
  }

  it("Space passes again once the sheet is closed", () => {
    render(<Harness panel="settings" />);
    act(() => useTableStore.getState().setOpenPanel("settings"));
    act(() => useTableStore.getState().setOpenPanel(null));
    press(document.body, " ");
    act(() => { vi.advanceTimersByTime(2_000); });
    expect(dispatchActionMock.mock.calls.some(([a]) => a.type === "PassPriority")).toBe(true);
  });
});
