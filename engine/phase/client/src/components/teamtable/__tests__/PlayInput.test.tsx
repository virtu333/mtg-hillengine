import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction, GameState, Keyword, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { ActionCorner, BUTTON_SETTLE_MS } from "../ActionCorner.tsx";
import { aimAtPlayer, clickWhileDeclaringAttackers, declaredAttacks } from "../attackAim.ts";
import { keywordHelp } from "../CardDetail.tsx";
import { Hand } from "../Hand.tsx";
import { STEP_WALK_MS, useWalkingIndex } from "../StepStrip.tsx";
import { useTableStore } from "../tableStore.ts";

const dispatchMock = vi.fn(() => Promise.resolve());

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: (...args: unknown[]) => dispatchMock(...(args as [])),
}));
vi.mock("../../../game/manaPaymentPreview.ts", () => ({
  previewAutomaticManaPayment: () => Promise.resolve([]),
}));
vi.mock("../../card/CardImage.tsx", () => ({
  CardImage: ({ cardName }: { cardName: string }) => <div aria-label={cardName} />,
}));

let now = 10_000;

function show(waitingFor: WaitingFor, extra: Partial<GameState> = {}, legal: Record<string, GameAction[]> = {}) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    ...extra,
  });
  useGameStore.setState({
    gameMode: "online",
    gameState: state,
    waitingFor,
    legalActions: Object.values(legal).flat(),
    legalActionsByObject: legal,
  });
}

beforeEach(() => {
  dispatchMock.mockClear();
  useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
  now = 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
  useUiStore.getState().clearCombatSelection();
  useTableStore.getState().reset();
});

describe("picking up a hand card", () => {
  const SIREN = 10;
  const cast: GameAction = { type: "CastSpell", data: { object_id: SIREN, card_id: SIREN, targets: [] } };

  function priorityWithSiren() {
    const siren = buildGameObject({
      id: SIREN,
      card_id: SIREN,
      zone: "Hand",
      name: "Spyglass Siren",
      card_types: { supertypes: [], core_types: ["Creature"], subtypes: ["Siren", "Pirate"] },
    });
    const players = [buildPlayer({ id: 0, hand: [SIREN] }), buildPlayer({ id: 1 })];
    show({ type: "Priority", data: { player: 0 } } as WaitingFor, { players, objects: { [SIREN]: siren } }, { [String(SIREN)]: [cast] });
  }

  it("lifts on the first click and plays on the second", () => {
    priorityWithSiren();
    const { container } = render(
      <>
        <Hand playerId={0} stageWidth={1440} top={722} />
        <ActionCorner opponentName="Ana" combat={null} />
      </>,
    );
    const card = container.querySelector(`.tt-hand [data-object-id="${SIREN}"]`) as HTMLElement;
    fireEvent.click(card);
    expect(dispatchMock).not.toHaveBeenCalled();
    expect(card.className).toContain("tt-sel");
    expect(screen.getByRole("button", { name: "Cast Spyglass Siren" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Put back" })).toBeTruthy();

    fireEvent.click(card);
    expect(dispatchMock).toHaveBeenCalledWith(cast);
    expect(useTableStore.getState().liftedId).toBeNull();
  });

  it("plays from the main button, and Esc or Put back lowers the card", () => {
    priorityWithSiren();
    const { container } = render(
      <>
        <Hand playerId={0} stageWidth={1440} top={722} />
        <ActionCorner opponentName="Ana" combat={null} />
      </>,
    );
    const card = container.querySelector(`.tt-hand [data-object-id="${SIREN}"]`) as HTMLElement;
    fireEvent.click(card);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useTableStore.getState().liftedId).toBeNull();
    expect(screen.getByRole("button", { name: "Pass" })).toBeTruthy();

    fireEvent.click(card);
    fireEvent.click(screen.getByRole("button", { name: "Put back" }));
    expect(useTableStore.getState().liftedId).toBeNull();

    fireEvent.click(card);
    now += BUTTON_SETTLE_MS + 10;
    fireEvent.click(screen.getByRole("button", { name: "Cast Spyglass Siren" }));
    expect(dispatchMock).toHaveBeenCalledWith(cast);
  });

  it("keeps the card up when the same Esc already closed a panel", () => {
    priorityWithSiren();
    const { container } = render(<Hand playerId={0} stageWidth={1440} top={722} />);
    // Stands in for the panel's own Esc handler, registered before the card was picked up.
    const panelEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", panelEsc, true);
    const card = container.querySelector(`.tt-hand [data-object-id="${SIREN}"]`) as HTMLElement;
    fireEvent.click(card);
    fireEvent.keyDown(window, { key: "Escape" });
    window.removeEventListener("keydown", panelEsc, true);
    expect(useTableStore.getState().liftedId).toBe(SIREN);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useTableStore.getState().liftedId).toBeNull();
  });

  it("puts the card back when priority moves on", () => {
    priorityWithSiren();
    const { container } = render(<Hand playerId={0} stageWidth={1440} top={722} />);
    fireEvent.click(container.querySelector(`.tt-hand [data-object-id="${SIREN}"]`) as HTMLElement);
    expect(useTableStore.getState().liftedId).toBe(SIREN);
    act(() => {
      const waitingFor = { type: "Priority", data: { player: 1 } } as WaitingFor;
      useGameStore.setState({ waitingFor, legalActionsByObject: {}, legalActions: [] });
    });
    expect(useTableStore.getState().liftedId).toBeNull();
  });
});

describe("attacking by clicking", () => {
  const CURIOSITY = 1;
  const SIREN = 2;
  const VIVIEN = 9;
  const ana = { type: "Player", data: 1 } as const;
  const vivien = { type: "Planeswalker", data: VIVIEN } as const;

  function declare(targets: (typeof ana | typeof vivien)[]) {
    show({
      type: "DeclareAttackers",
      data: {
        player: 0,
        valid_attacker_ids: [CURIOSITY, SIREN],
        valid_attack_targets: targets,
        valid_attack_targets_by_attacker: { [CURIOSITY]: targets, [SIREN]: targets },
      },
    } as WaitingFor);
    useUiStore.getState().setCombatMode("attackers");
  }
  const attacks = () =>
    declaredAttacks(useGameStore.getState().gameState, useUiStore.getState().selectedAttackers, useTableStore.getState().attackAims);

  it("sends a clicked creature at the player, and a click on a planeswalker after it redirects it", () => {
    declare([ana, vivien]);
    clickWhileDeclaringAttackers(SIREN);
    expect(attacks()).toEqual([[SIREN, ana]]);
    expect(useTableStore.getState().aimingAttacker).toBe(SIREN);

    clickWhileDeclaringAttackers(VIVIEN);
    expect(attacks()).toEqual([[SIREN, vivien]]);
    expect(useTableStore.getState().aimingAttacker).toBeNull();

    clickWhileDeclaringAttackers(CURIOSITY);
    expect(attacks()).toEqual([[SIREN, vivien], [CURIOSITY, ana]]);
  });

  it("takes the picked attacker out on a second click, and picks another attacker to re-aim it", () => {
    declare([ana, vivien]);
    clickWhileDeclaringAttackers(SIREN);
    clickWhileDeclaringAttackers(VIVIEN);
    clickWhileDeclaringAttackers(CURIOSITY);
    clickWhileDeclaringAttackers(CURIOSITY);
    expect(attacks()).toEqual([[SIREN, vivien]]);

    // The Siren is in but not picked: a click picks it, the player's life total sends it back at them.
    clickWhileDeclaringAttackers(SIREN);
    expect(useTableStore.getState().aimingAttacker).toBe(SIREN);
    expect(aimAtPlayer(1)).toBe(true);
    expect(attacks()).toEqual([[SIREN, ana]]);
  });

  it("toggles attackers with one click each when the player is the only target", () => {
    declare([ana]);
    clickWhileDeclaringAttackers(SIREN);
    expect(useTableStore.getState().aimingAttacker).toBeNull();
    expect(attacks()).toEqual([[SIREN, ana]]);
    clickWhileDeclaringAttackers(SIREN);
    expect(attacks()).toEqual([]);
  });
});

describe("the step strip walk", () => {
  it("walks through the skipped steps one at a time with full motion", () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(({ target, turn, level }) => useWalkingIndex(target, turn, level), {
      initialProps: { target: 2, turn: 5, level: "full" as const },
    });
    expect(result.current).toBe(2);
    rerender({ target: 4, turn: 5, level: "full" });
    expect(result.current).toBe(3);
    act(() => vi.advanceTimersByTime(STEP_WALK_MS));
    expect(result.current).toBe(4);

    // A new turn walks up from its first step.
    rerender({ target: 2, turn: 6, level: "full" });
    expect(result.current).toBe(0);
    act(() => vi.advanceTimersByTime(STEP_WALK_MS * 2));
    expect(result.current).toBe(2);
  });

  it("jumps straight there with reduced motion", () => {
    const { result, rerender } = renderHook(({ target, turn, level }) => useWalkingIndex(target, turn, level), {
      initialProps: { target: 2, turn: 5, level: "reduced" as "reduced" | "full" | "off" },
    });
    rerender({ target: 8, turn: 5, level: "reduced" });
    expect(result.current).toBe(8);
  });
});

describe("card details", () => {
  it("explains keywords whose line has no reminder of its own", () => {
    const flying = "Flying" as unknown as Keyword;
    expect(keywordHelp([flying], "Flying\nWhen this creature enters, create a Map token.").map((k) => k.name)).toEqual(["Flying"]);
    expect(keywordHelp([flying], "Flying (This creature can't be blocked except by creatures with flying or reach.)")).toEqual([]);
  });
});
