import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameState, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { ActionCorner, BUTTON_SETTLE_MS } from "../ActionCorner.tsx";
import { EMPTY_DECLARATION_SETTLE_MS, useCombatMarks, useTableCombat } from "../Combat.tsx";
import { StackColumn } from "../StackColumn.tsx";
import { usePassRun } from "../../../game/passRun.ts";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

let now = 10_000;

function show(waitingFor: WaitingFor, extra: Partial<GameState> = {}) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

describe("team table review fixes", () => {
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

  it("lets a spell on the stack be chosen as a target", () => {
    const bolt = buildGameObject({ id: 7, card_id: 7, zone: "Stack", name: "Shock", controller: 1, owner: 1 });
    show(
      {
        type: "TargetSelection",
        data: {
          player: 0,
          target_slots: [],
          selection: { current_slot: 0, current_legal_targets: [{ Object: 7 }, { Player: 1 }] },
        },
      } as unknown as WaitingFor,
      {
        objects: { 7: bolt },
        stack: [{ id: 7, source_id: 7, controller: 1, kind: { type: "Spell", data: { card_id: 7 } } }],
      },
    );
    const { container } = render(<StackColumn top={150} nameOf={(p) => (p === 0 ? "You" : "Ana")} />);
    const ringed = container.querySelector(".tt-tgt");
    expect(ringed).not.toBeNull();
    fireEvent.click(ringed!);
    expect(dispatchMock).toHaveBeenCalledWith({ type: "ChooseTarget", data: { target: { Object: 7 } } });
  });

  // New-teammate review S1: "No blocks" armed on the first click and needed a
  // second one inside a window, which looked like a frozen game.
  it("declares no blocks on one click", () => {
    show({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } });
    const { result } = renderHook(() => useTableCombat());
    expect(result.current.prompt?.button.text).toBe("No blocks");

    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    expect(dispatchMock).toHaveBeenCalledWith({ type: "DeclareBlockers", data: { assignments: [] } });
  });

  // Review of the one-click "No blocks": a blocker picked but not yet given
  // its attacker made the button read "No blocks", and one click threw the
  // half-made block away.
  it("turns the button into Cancel while a picked blocker waits for its attacker", () => {
    show({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } });
    const { result } = renderHook(() => useTableCombat());
    act(() => useUiStore.getState().setPendingBlocker(3));
    expect(result.current.prompt?.button.text).toBe("Cancel");

    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).not.toHaveBeenCalled();
    expect(useUiStore.getState().pendingBlocker).toBeNull();
    expect(result.current.prompt?.button.text).toBe("No blocks");
  });

  it("turns Block into Cancel while another picked blocker waits, so the blocks aren't sent without it", () => {
    show({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3, 4], valid_block_targets: { 3: [9], 4: [9] } } });
    const { result } = renderHook(() => useTableCombat());
    act(() => useUiStore.getState().assignBlocker(3, 9));
    expect(result.current.prompt?.button.text).toBe("Block");
    act(() => useUiStore.getState().setPendingBlocker(4));
    expect(result.current.prompt?.button.text).toBe("Cancel");

    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).not.toHaveBeenCalled();
    expect(useUiStore.getState().pendingBlocker).toBeNull();
    expect(result.current.prompt?.button.text).toBe("Block");
  });

  it("ignores No attacks clicked just after the prompt arrives, as a second click on Pass would be", () => {
    show({ type: "Priority", data: { player: 0 } } as WaitingFor);
    const { result } = renderHook(() => useTableCombat());
    act(() => show({ type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3] } } as unknown as WaitingFor));
    now += 300;
    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).not.toHaveBeenCalled();

    now += EMPTY_DECLARATION_SETTLE_MS;
    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    expect(dispatchMock).toHaveBeenCalledWith({ type: "DeclareAttackers", data: { attacks: [] } });
  });

  // Outside review 2026-12-15: the ignored click had no sign; the button
  // looked ready and did nothing.
  it("shows No attacks as not yet clickable while its click is still ignored", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      function Table() {
        const { prompt } = useTableCombat();
        return <ActionCorner opponentName="Ana" combat={prompt} />;
      }
      show({ type: "Priority", data: { player: 0 } } as WaitingFor);
      render(<Table />);
      act(() => show({ type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3] } } as unknown as WaitingFor));
      expect(screen.getByRole("button", { name: "No attacks" })).toBeDisabled();
      // Picking an attacker makes the button send a declaration: ready at once.
      act(() => useUiStore.getState().selectAllAttackers([3]));
      expect(screen.getByRole("button", { name: "Attack with 1" })).toBeEnabled();
      act(() => useUiStore.getState().selectAllAttackers([]));

      now += EMPTY_DECLARATION_SETTLE_MS;
      await act(async () => vi.advanceTimersByTimeAsync(EMPTY_DECLARATION_SETTLE_MS));
      const button = screen.getByRole("button", { name: "No attacks" });
      expect(button).toBeEnabled();
      fireEvent.click(button);
      expect(dispatchMock).toHaveBeenCalledWith({ type: "DeclareAttackers", data: { attacks: [] } });

      act(() => show({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [3], valid_block_targets: { 3: [9] } } }));
      expect(screen.getByRole("button", { name: "No blocks" })).toBeDisabled();
      now += EMPTY_DECLARATION_SETTLE_MS;
      await act(async () => vi.advanceTimersByTimeAsync(EMPTY_DECLARATION_SETTLE_MS));
      expect(screen.getByRole("button", { name: "No blocks" })).toBeEnabled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("declares no attacks on one click", () => {
    show({ type: "DeclareAttackers", data: { player: 0, valid_attacker_ids: [3] } } as unknown as WaitingFor);
    const { result } = renderHook(() => useTableCombat());
    expect(result.current.prompt?.button.text).toBe("No attacks");

    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    expect(dispatchMock).toHaveBeenCalledWith({ type: "DeclareAttackers", data: { attacks: [] } });
  });

  it("drops a click that lands just after the main button changed meaning", () => {
    show({ type: "Priority", data: { player: 0 } } as WaitingFor);
    const { rerender } = render(<ActionCorner opponentName="Ana" combat={null} />);
    now += BUTTON_SETTLE_MS + 10;
    fireEvent.click(screen.getByRole("button", { name: "Pass" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "PassPriority" });
    dispatchMock.mockClear();

    const combat = { kind: "blockers" as const, prompt: "Choose blockers", preview: null, button: { text: "No blocks", onClick: vi.fn() }, side: null, menu: [] };
    rerender(<ActionCorner opponentName="Ana" combat={combat} />);
    now += 60;
    fireEvent.click(screen.getByRole("button", { name: "No blocks" }));
    expect(combat.button.onClick).not.toHaveBeenCalled();

    now += BUTTON_SETTLE_MS;
    fireEvent.click(screen.getByRole("button", { name: "No blocks" }));
    expect(combat.button.onClick).toHaveBeenCalledTimes(1);
  });

  // E2E priority.spec (2026-12-15): Ana's stack resolved hands-off, so Ben's
  // Resolve on her top spell came straight back as Resolve on the next one,
  // and a quick second click (a fresh press, not detail 2) passed on that too.
  it("drops a click that lands just after a new prompt under the same label", () => {
    // Resolve on one spell becomes Resolve on the next when the opponent
    // passes straight back: the stack's top is the new decision.
    const spell = (id: number) => ({ id, source_id: id, controller: 1, kind: { type: "Spell", data: { card_id: id } } });
    const priority = { type: "Priority", data: { player: 0 } } as WaitingFor;
    show(priority, { stack: [spell(7)] } as unknown as Partial<GameState>);
    render(<ActionCorner opponentName="Ana" combat={null} />);
    now += BUTTON_SETTLE_MS + 10;
    const label = "Resolve";
    fireEvent.click(screen.getByRole("button", { name: label }));
    expect(dispatchMock).toHaveBeenCalledTimes(1);
    dispatchMock.mockClear();

    act(() => show(priority, { stack: [spell(8)] } as unknown as Partial<GameState>));
    expect(screen.getByRole("button", { name: label })).toBeTruthy();
    now += 50;
    fireEvent.click(screen.getByRole("button", { name: label }));
    expect(dispatchMock).not.toHaveBeenCalled();

    now += BUTTON_SETTLE_MS;
    fireEvent.click(screen.getByRole("button", { name: label }));
    expect(dispatchMock).toHaveBeenCalledTimes(1);
  });

  it("takes a click when an update repeats the same prompt", () => {
    const priority = { type: "Priority", data: { player: 0 } } as WaitingFor;
    show(priority);
    render(<ActionCorner opponentName="Ana" combat={null} />);
    now += BUTTON_SETTLE_MS + 10;
    // The same decision, published again as a new object: not a new prompt.
    act(() => show({ type: "Priority", data: { player: 0 } } as WaitingFor));
    now += 50;
    fireEvent.click(screen.getByRole("button", { name: "Pass" }));
    expect(dispatchMock).toHaveBeenCalledTimes(1);
  });

  it("names what each menace attacker attacks while blocks are chosen", () => {
    const rogue = (id: number) => buildGameObject({ id, card_id: id, zone: "Battlefield", name: "Rogue", controller: 1, owner: 1 });
    const kaito = buildGameObject({ id: 8, card_id: 8, zone: "Battlefield", name: "Kaito", controller: 0, owner: 0 });
    show(
      {
        type: "DeclareBlockers",
        data: {
          player: 0,
          valid_blocker_ids: [3],
          valid_block_targets: { 3: [5, 6] },
          block_requirements: { 5: { count: 2 }, 6: { count: 2 } },
        },
      } as unknown as WaitingFor,
      {
        objects: { 5: rogue(5), 6: rogue(6), 8: kaito },
        combat: {
          attackers: [
            { object_id: 5, defending_player: 0, attack_target: { type: "Player", data: 0 }, blocked: false },
            { object_id: 6, defending_player: 0, attack_target: { type: "Object", data: 8 }, blocked: false },
          ],
          blocker_assignments: {},
          blocker_to_attacker: {},
        },
      } as unknown as Partial<GameState>,
    );
    useUiStore.setState({ combatMode: "blockers" });
    const { result } = renderHook(() => useCombatMarks());
    expect(result.current(5, false).chip).toBe("#1 → you · Needs 2 blockers");
    expect(result.current(6, false).chip).toBe("#2 → Kaito · Needs 2 blockers");
    useUiStore.setState({ combatMode: null });
  });

  it("does not send a block kept from an earlier prompt", () => {
    // Creature 1 was assigned to attacker 5; the fresh prompt lets only creature 2 block.
    useUiStore.setState({ blockerAssignments: new Map([[1, new Set([5])]]) });
    show({ type: "DeclareBlockers", data: { player: 0, valid_blocker_ids: [2], valid_block_targets: { 2: [5] } } } as unknown as WaitingFor);
    const { result } = renderHook(() => useTableCombat());
    expect(result.current.prompt?.button.text).toBe("No blocks");
    now += EMPTY_DECLARATION_SETTLE_MS + 1;
    act(() => result.current.prompt!.button.onClick());
    expect(dispatchMock).toHaveBeenCalledWith({ type: "DeclareBlockers", data: { assignments: [] } });
    expect(dispatchMock).not.toHaveBeenCalledWith({ type: "DeclareBlockers", data: { assignments: [[1, 5]] } });
  });

  it("keeps an attacker blocked after its blocker leaves", () => {
    const attacker = buildGameObject({ id: 5, card_id: 5, zone: "Battlefield", name: "Bear", controller: 1, owner: 1 });
    show({ type: "Priority", data: { player: 0 } } as WaitingFor, {
      objects: { 5: attacker },
      combat: {
        attackers: [{ object_id: 5, defending_player: 0, attack_target: { type: "Player", data: 0 }, blocked: true }],
        blocker_assignments: {},
        blocker_to_attacker: {},
      },
    } as unknown as Partial<GameState>);
    const { result } = renderHook(() => useCombatMarks());
    expect(result.current(5, false).chip).toBe("Blocked");
  });
  // V0.9 review: Pass all pressed while waiting in Ana's end step and let go
  // (Shift held) after my turn arrived started "always" on my turn and gave
  // all of it away. A press binds to the window it began on.
  it("Pass all pressed in Ana's turn and let go in mine starts nothing", () => {
    usePassRun.getState().cancel();
    show({ type: "Priority", data: { player: 1 } }, { active_player: 1, turn_number: 6, phase: "End" } as Partial<GameState>);
    render(<ActionCorner opponentName="Ana" combat={null} />);
    const pill = screen.getByRole("button", { name: "Pass all" });
    fireEvent.pointerDown(pill, { button: 0 });
    act(() => show({ type: "Priority", data: { player: 0 } }, { active_player: 0, turn_number: 7, phase: "PreCombatMain" } as Partial<GameState>));
    now += BUTTON_SETTLE_MS * 2;
    fireEvent.click(screen.getByRole("button", { name: "Pass all" }), { detail: 1, shiftKey: true });
    expect(usePassRun.getState().run).toBeNull();

    // A press that begins and ends on the same window starts the run.
    fireEvent.pointerDown(screen.getByRole("button", { name: "Pass all" }), { button: 0 });
    fireEvent.click(screen.getByRole("button", { name: "Pass all" }), { detail: 1, shiftKey: true });
    expect(usePassRun.getState().run).toMatchObject({ kind: "always", turn: 7 });
    usePassRun.getState().cancel();
  });
});
