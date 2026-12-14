import { cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameState, Keyword, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { useCombatMarks, useTableCombat } from "../Combat.tsx";
import { Plate } from "../Plates.tsx";
import { grantedKeywords } from "../TableCard.tsx";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));

function show(waitingFor: WaitingFor, extra: Partial<GameState> = {}) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

describe("team table shows state that lives off the rows", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
  });
  afterEach(() => {
    cleanup();
    useUiStore.getState().clearCombatSelection();
  });

  it("lists only keywords the card wasn't printed with", () => {
    const badges = ["Flying", "Vigilance", { Ward: { Mana: "{2}" } }] as unknown as Keyword[];
    const base = ["Vigilance"] as unknown as Keyword[];
    const gained = grantedKeywords(badges, base);
    expect(gained).toContain("Flying");
    expect(gained).not.toContain("Vigilance");
    expect(gained.some((k) => k.startsWith("Ward"))).toBe(true);
  });

  it("shows an emblem and a Curse on the player, and lets a target prompt pick the Curse", () => {
    const emblem = buildGameObject({ id: 40, card_id: 40, zone: "Command", name: "Emblem", controller: 0, owner: 0, is_emblem: true });
    const curse = buildGameObject({ id: 41, card_id: 41, zone: "Battlefield", name: "Curse of Opulence", controller: 1, owner: 1 });
    show(
      {
        type: "TargetSelection",
        data: { player: 0, target_slots: [], selection: { current_slot: 0, current_legal_targets: [{ Object: 41 }] } },
      } as unknown as WaitingFor,
      {
        objects: { 40: emblem, 41: curse },
        command_zone: [40],
        derived: { auras_attached_to_player: { 0: [41] } },
      } as unknown as Partial<GameState>,
    );
    render(<Plate playerId={0} name="You" sub="" top={0} near hasPriority={false} />);
    expect(screen.getByRole("button", { name: "Emblem" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Target Curse of Opulence" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "ChooseTarget", data: { target: { Object: 41 } } });
  });

  it("says when a creature must attack", () => {
    show({
      type: "DeclareAttackers",
      data: { player: 0, valid_attacker_ids: [5], attacker_constraints: { 5: { kind: "MustAttack", defenders: [] } } },
    });
    renderHook(() => useTableCombat());
    const { result } = renderHook(() => useCombatMarks());
    expect(result.current(5, true).chip).toBe("Must attack");
  });
});
