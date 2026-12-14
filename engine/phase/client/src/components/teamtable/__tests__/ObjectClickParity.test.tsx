import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction, GameState, SubmitResult, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildEngineAdapterMock } from "../../../test/factories/engineAdapterFactory.ts";
import { buildGameObject, buildObjectMap } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayers, buildPriorityWaitingFor } from "../../../test/factories/gameStateFactory.ts";
import { BoardInteractionContext, buildBoardInteractionState } from "../../board/BoardInteractionContext.tsx";
import { PermanentCard } from "../../board/PermanentCard.tsx";
import { clickObject } from "../objectClick.ts";

/*
 * Review test 5: objectClick.ts is a hand copy of PermanentCard's click
 * order. The same click in the same prompt must send the same action from
 * both, so the next subtree pull can't make them drift unseen.
 */

vi.mock("../../card/CardImage.tsx", () => ({
  CardImage: ({ cardName }: { cardName: string }) => <div aria-label={cardName} />,
}));

const BEAR = 1;

function bearState(waitingFor: WaitingFor): GameState {
  const bear = buildGameObject({
    id: BEAR,
    card_id: 100,
    zone: "Battlefield",
    name: "Formidable Speaker",
    power: 2,
    toughness: 2,
    card_types: { supertypes: [], core_types: ["Creature"], subtypes: ["Elf"] },
    base_power: 2,
    base_toughness: 2,
    entered_battlefield_turn: null,
  });
  return buildGameState({
    players: buildPlayers([0, 1]),
    objects: buildObjectMap(bear),
    battlefield: [BEAR],
    stack: [],
    waiting_for: waitingFor,
  });
}

function install(waitingFor: WaitingFor, legal: GameAction[]) {
  const state = bearState(waitingFor);
  const adapter = buildEngineAdapterMock(state, {
    submitAction: vi.fn().mockResolvedValue({ events: [], log_entries: [] } satisfies SubmitResult),
  });
  act(() => {
    useGameStore.setState({
      adapter,
      gameState: state,
      waitingFor,
      gameMode: "ai",
      legalActions: legal,
      legalActionsByObject: legal.length ? { [String(BEAR)]: legal } : {},
    });
  });
  return adapter;
}

async function phaseBoardSends(waitingFor: WaitingFor, legal: GameAction[]): Promise<unknown[][]> {
  const adapter = install(waitingFor, legal);
  const store = useGameStore.getState();
  const board = buildBoardInteractionState(store.gameState, store.waitingFor, store.legalActionsByObject, true, true);
  const { container } = render(
    <BoardInteractionContext.Provider value={board}>
      <PermanentCard objectId={BEAR} />
    </BoardInteractionContext.Provider>,
  );
  fireEvent.click(container.querySelector(`[data-object-id="${BEAR}"]`) as HTMLElement);
  await new Promise((r) => setTimeout(r, 20));
  cleanup();
  return (adapter.submitAction as ReturnType<typeof vi.fn>).mock.calls.map((c) => c.slice(0, 1));
}

async function tableSends(waitingFor: WaitingFor, legal: GameAction[]): Promise<unknown[][]> {
  const adapter = install(waitingFor, legal);
  act(() => {
    clickObject(BEAR);
  });
  await new Promise((r) => setTimeout(r, 20));
  return (adapter.submitAction as ReturnType<typeof vi.fn>).mock.calls.map((c) => c.slice(0, 1));
}

const cases: { name: string; waitingFor: WaitingFor; legal: GameAction[] }[] = [
  {
    name: "activates the offered ability",
    waitingFor: buildPriorityWaitingFor(),
    legal: [{ type: "ActivateAbility", data: { source_id: BEAR, ability_index: 0 } }],
  },
  {
    name: "chooses the permanent as a target",
    waitingFor: {
      type: "TargetSelection",
      data: {
        player: 0,
        target_slots: [],
        selection: { current_slot: 0, current_legal_targets: [{ Object: BEAR }, { Player: 1 }] },
      },
    } as unknown as WaitingFor,
    legal: [],
  },
  {
    name: "does nothing when the prompt offers nothing for it",
    waitingFor: buildPriorityWaitingFor(),
    legal: [],
  },
];

describe("table clicks match Phase's board clicks", () => {
  beforeEach(() => {
    window.matchMedia = ((query: string) => ({
      matches: query === "(hover: hover)" || query === "(any-hover: hover)",
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })) as unknown as typeof window.matchMedia;
    act(() => {
      usePreferencesStore.setState({ spellPaymentMode: "auto", animationSpeedMultiplier: 0, battlefieldCardDisplay: "full_card", showKeywordStrip: false });
      useUiStore.setState({ manualManaOverride: false, pendingAbilityChoice: null });
    });
  });
  afterEach(() => {
    cleanup();
    act(() => useGameStore.getState().reset());
  });

  for (const c of cases) {
    it(c.name, async () => {
      const phase = await phaseBoardSends(c.waitingFor, c.legal);
      act(() => useGameStore.getState().reset());
      const table = await tableSends(c.waitingFor, c.legal);
      expect(table).toEqual(phase);
      if (c.legal.length || c.waitingFor.type === "TargetSelection") expect(table.length).toBe(1);
    });
  }
});
