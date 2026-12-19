import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { GameEvent } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { RevealReceipt } from "../RevealReceipt.tsx";

const revealed = (ids: number[], names: string[]) =>
  ({ type: "CardsRevealed", data: { player: 1, card_ids: ids, card_names: names } }) as unknown as GameEvent;

describe("the reveal panel", () => {
  beforeEach(() => {
    useMultiplayerStore.setState({ activePlayerId: 0 });
    const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })], turn_number: 4 });
    useGameStore.setState({ gameMode: "online", gameState: state, events: [] });
  });
  afterEach(() => cleanup());

  // Outside review 2026-12-19: the server keeps the names of revealed cards that went to a
  // hidden library spot (put on the bottom) but not their ids, and the panel took an empty id
  // list for "every revealed card is back in the library" and hid the reveal at once.
  it("keeps a reveal whose cards all went to hidden library spots", () => {
    render(<RevealReceipt viewer={0} top={0} />);
    act(() => useGameStore.setState({ events: [revealed([], ["Island", "Negate"])] }));
    expect(screen.getByText(/reveals Island, Negate/)).toBeInTheDocument();
  });

  it("still goes when an undo puts the revealed card back in the library", () => {
    const card = buildGameObject({ id: 7, name: "Negate", zone: "Hand", owner: 1, controller: 1 });
    const state = useGameStore.getState().gameState!;
    useGameStore.setState({ gameState: { ...state, objects: { ...state.objects, 7: card } } });
    render(<RevealReceipt viewer={0} top={0} />);
    act(() => useGameStore.setState({ events: [revealed([7], ["Negate"])] }));
    expect(screen.getByText(/reveals Negate/)).toBeInTheDocument();
    act(() => {
      const now = useGameStore.getState().gameState!;
      useGameStore.setState({ gameState: { ...now, objects: { ...now.objects, 7: { ...card, zone: "Library" } } } });
    });
    expect(screen.queryByText(/reveals Negate/)).toBeNull();
  });
});
