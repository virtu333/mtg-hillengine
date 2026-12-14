import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { CONFIRM_MIN_MS, useTableCombat } from "../Combat.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());
vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

let now = 10_000;

/** What a reconnect does to the stores: a fresh copy of the server's state. */
function receive(waitingFor: WaitingFor) {
  const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], waiting_for: waitingFor });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

const attackers = (): WaitingFor =>
  ({ type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3, 4] } }) as unknown as WaitingFor;
const blockers = (): WaitingFor =>
  ({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } }) as unknown as WaitingFor;

describe("reconnecting in the middle of a declaration", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
    now = 10_000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    useUiStore.getState().clearCombatSelection();
  });

  it("keeps the attackers picked before the drop", () => {
    receive(attackers());
    const { result } = renderHook(() => useTableCombat());
    act(() => {
      useUiStore.getState().toggleAttacker(3);
      useUiStore.getState().toggleAttacker(4);
    });
    expect(result.current.prompt?.button.text).toBe("Attack with 2");

    act(() => receive(attackers()));
    expect(useUiStore.getState().selectedAttackers).toEqual([3, 4]);
    expect(result.current.prompt?.button.text).toBe("Attack with 2");
  });

  it("disarms a half-confirmed No attacks, so one click after the reconnect does nothing", () => {
    receive(attackers());
    const { result } = renderHook(() => useTableCombat());
    act(() => result.current.prompt!.button.onClick());
    expect(result.current.prompt?.button.text).toBe("Confirm no attacks");

    act(() => receive(attackers()));
    expect(result.current.prompt?.button.text).toBe("No attacks");
    now += CONFIRM_MIN_MS + 10;
    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).not.toHaveBeenCalled();
  });

  it("keeps finished blocks but drops a blocker still waiting for its attacker", () => {
    receive(blockers());
    const { result } = renderHook(() => useTableCombat());
    act(() => useUiStore.getState().assignBlocker(3, 9));
    act(() => useUiStore.getState().setPendingBlocker(3));

    act(() => receive(blockers()));
    expect(useUiStore.getState().pendingBlocker).toBeNull();
    expect(useUiStore.getState().blockerAssignments.get(3)?.has(9)).toBe(true);
    expect(result.current.prompt?.button.text).toBe("Block");
  });

  it("clears the picks when the declaration was already sent before the drop", () => {
    receive(attackers());
    const { result } = renderHook(() => useTableCombat());
    act(() => useUiStore.getState().toggleAttacker(3));

    act(() => receive({ type: "Priority", data: { player: 0 } } as WaitingFor));
    expect(result.current.prompt).toBeNull();
    expect(useUiStore.getState().selectedAttackers).toEqual([]);
  });
});
