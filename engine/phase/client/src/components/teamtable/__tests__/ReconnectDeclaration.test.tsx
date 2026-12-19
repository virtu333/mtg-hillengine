import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { useTableCombat } from "../Combat.tsx";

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

  // The same prompt sent again is also what the opponent changing a stop looks
  // like, in the middle of a pick (review 2026-12-18, RC-01): nothing is dropped.
  it("keeps finished blocks and a picked-up blocker when the same prompt comes again", () => {
    receive(blockers());
    const { result } = renderHook(() => useTableCombat());
    act(() => useUiStore.getState().assignBlocker(3, 9));
    act(() => useUiStore.getState().setPendingBlocker(3));

    act(() => receive(blockers()));
    expect(useUiStore.getState().pendingBlocker).toBe(3);
    expect(useUiStore.getState().blockerAssignments.get(3)?.has(9)).toBe(true);
    // The blocker is still in hand, so the button still offers to put it down.
    expect(result.current.prompt?.button.text).toBe("Cancel");
    act(() => useUiStore.getState().setPendingBlocker(null));
    expect(result.current.prompt?.button.text).toBe("Block");
  });

  it("drops a picked-up blocker when the blockers prompt that comes back is a different one", () => {
    receive(blockers());
    renderHook(() => useTableCombat());
    act(() => useUiStore.getState().setPendingBlocker(3));

    act(() => receive({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3, 4], valid_block_targets: { 3: [9], 4: [9] } } } as unknown as WaitingFor));
    expect(useUiStore.getState().pendingBlocker).toBeNull();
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
