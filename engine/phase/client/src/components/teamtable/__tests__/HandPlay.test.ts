import { act } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { GameAction, SubmitResult } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { buildEngineAdapterMock } from "../../../test/factories/engineAdapterFactory.ts";
import { buildGameObject, buildObjectMap } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayers, buildPriorityWaitingFor } from "../../../test/factories/gameStateFactory.ts";
import { playFromHand } from "../handPlay.ts";

const CARD = 1;

function install(coreTypes: string[], legal: GameAction[]) {
  const card = buildGameObject({
    id: CARD,
    card_id: 100,
    zone: "Hand",
    name: "Disciple of Freyalise",
    card_types: { supertypes: [], core_types: coreTypes, subtypes: [] },
  });
  const waitingFor = buildPriorityWaitingFor({ data: { player: 0 } });
  const state = buildGameState({
    players: buildPlayers([0, 1]),
    objects: buildObjectMap(card),
    waiting_for: waitingFor,
  });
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
      legalActionsByObject: { [String(CARD)]: legal },
    });
    useUiStore.getState().setPendingAbilityChoice(null);
  });
  return adapter;
}

const playLand: GameAction = { type: "PlayLand", data: { object_id: CARD, card_id: 100 } };

afterEach(() => {
  act(() => useUiStore.getState().setPendingAbilityChoice(null));
});

describe("team table hand play", () => {
  it("asks before playing the land face of a card shown as a creature", async () => {
    const adapter = install(["Creature"], [playLand]);
    expect(playFromHand(CARD)).toBe(true);
    await new Promise((r) => setTimeout(r, 10));
    expect(adapter.submitAction).not.toHaveBeenCalled();
    expect(useUiStore.getState().pendingAbilityChoice?.actions).toEqual([playLand]);
  });

  it("plays a land card on one click", async () => {
    const adapter = install(["Land"], [playLand]);
    expect(playFromHand(CARD)).toBe(true);
    await new Promise((r) => setTimeout(r, 10));
    expect(useUiStore.getState().pendingAbilityChoice).toBeNull();
    expect(adapter.submitAction).toHaveBeenCalled();
  });
});
