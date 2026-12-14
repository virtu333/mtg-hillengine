import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameAction } from "../../../adapter/types.ts";
import { dispatchAction } from "../../../game/dispatch.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useUiStore } from "../../../stores/uiStore.ts";
import { gameObjectFactory } from "../../../test/factories/gameObjectFactory.ts";
import { gameStateFactory } from "../../../test/factories/gameStateFactory.ts";
import { PlayerHand } from "../PlayerHand.tsx";

vi.mock("../../../config/teamMode.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../config/teamMode.ts")>()),
  isTeamMode: () => true,
}));
vi.mock("../../../hooks/useCardImage.ts", () => ({
  useCardImage: () => ({ src: "card.png", isLoading: false, isRotated: false, isFlip: false }),
}));
vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(),
  dispatchInteraction: vi.fn(),
}));

const PLAYABLE = 401;
const UNPLAYABLE = 402;

const cast: GameAction = { type: "CastSpell", data: { object_id: PLAYABLE, card_id: 1, targets: [] } };

const handCard = (container: HTMLElement, id: number) =>
  container.querySelector(`[data-hand-card][data-object-id="${id}"]`) as HTMLElement;

describe("PlayerHand in the team build", () => {
  beforeEach(() => {
    const bolt = gameObjectFactory.instant().inHand().withId(PLAYABLE).named("Lightning Bolt").build();
    const other = gameObjectFactory.instant().inHand().withId(UNPLAYABLE).named("Giant Growth").build();
    const gameState = gameStateFactory
      .withPlayers({ id: 0, hand: [PLAYABLE, UNPLAYABLE] }, 1)
      .withObjects(bolt, other)
      .activePlayer(0)
      .inPhase("PreCombatMain")
      .priority(0)
      .build();
    useGameStore.setState({
      gameMode: "local",
      gameState,
      waitingFor: gameState.waiting_for,
      spellCosts: {},
      legalActions: [cast],
      legalActionsByObject: { [String(PLAYABLE)]: [cast] },
    });
  });

  afterEach(() => {
    cleanup();
    vi.mocked(dispatchAction).mockReset();
    useUiStore.setState({ pendingAbilityChoice: null });
    useGameStore.setState({
      gameMode: null,
      gameState: null,
      waitingFor: null,
      spellCosts: {},
      legalActions: [],
      legalActionsByObject: {},
    });
  });

  it("plays a playable card on one click", () => {
    const { container } = render(<PlayerHand />);
    fireEvent.click(handCard(container, PLAYABLE), { detail: 1 });
    expect(dispatchAction).toHaveBeenCalledExactlyOnceWith(cast);
  });

  it("plays only once on a double-click", () => {
    const { container } = render(<PlayerHand />);
    const card = handCard(container, PLAYABLE);
    fireEvent.click(card, { detail: 1 });
    fireEvent.click(card, { detail: 2 });
    fireEvent.doubleClick(card, { detail: 2 });
    expect(dispatchAction).toHaveBeenCalledExactlyOnceWith(cast);
  });

  it("does nothing on a click of a card with no legal play", () => {
    const { container } = render(<PlayerHand />);
    fireEvent.click(handCard(container, UNPLAYABLE), { detail: 1 });
    expect(dispatchAction).not.toHaveBeenCalled();
  });
});
