import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, ObjectId, RevealHandChoice, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { CardChoiceModal } from "../CardChoiceModal.tsx";

/**
 * The hand disruption scenarios from the team table information audit: the
 * chooser sees the whole hand the engine lets them see, can pick only the
 * eligible cards, reads why the others can't be picked, and the button says
 * what happens to the card.
 */

const dispatchMock = vi.fn();

vi.mock("../../../hooks/useGameDispatch.ts", () => ({
  useGameDispatch: () => dispatchMock,
}));

vi.mock("../../card/CardImage.tsx", () => ({
  CardImage: ({ cardName, faceDown }: { cardName: string; faceDown?: boolean }) => (
    <div role="img" aria-label={faceDown ? "Face-down card" : cardName} />
  ),
}));

const DURESS = 30;
const BAT = 31;
const SHOCK = 14;
const ELVES = 15;
const HAND: [ObjectId, string][] = [
  [11, "Island"],
  [12, "Island"],
  [13, "Island"],
  [SHOCK, "Shock"],
  [ELVES, "Llanowar Elves"],
  [16, "Mountain"],
  [17, "Forest"],
];

function card(id: ObjectId, name: string, owner: number, visible: boolean): GameObject {
  return buildGameObject({
    id,
    card_id: id,
    name,
    owner,
    controller: owner,
    zone: "Hand",
    display_visible_to_viewer: visible,
  });
}

/** B's hand (or A's, for a self-target) and the source, with what the viewer sees. */
function show(
  owner: number,
  eligible: ObjectId[],
  handChoice: RevealHandChoice,
  options: { optional?: boolean; hidden?: ObjectId[] } = {},
) {
  const objects: Record<number, GameObject> = {};
  for (const [id, name] of HAND) {
    objects[id] = card(id, name, owner, !(options.hidden ?? []).includes(id));
  }
  objects[DURESS] = buildGameObject({ id: DURESS, card_id: DURESS, name: "Duress", zone: "Stack", owner: 0 });
  objects[BAT] = buildGameObject({ id: BAT, card_id: BAT, name: "Deep-Cavern Bat", zone: "Battlefield", owner: 0 });
  const waitingFor: WaitingFor = {
    type: "RevealChoice",
    data: {
      player: 0,
      cards: eligible,
      filter: null,
      optional: options.optional,
      hand_choice: handChoice,
    },
  };
  const hand = HAND.map(([id]) => id);
  const state = buildGameState({
    players: [
      buildPlayer({ id: 0, hand: owner === 0 ? hand : [] }),
      buildPlayer({ id: 1, hand: owner === 1 ? hand : [] }),
    ],
    objects,
    waiting_for: waitingFor,
    next_object_id: 100,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
}

const duress = (owner = 1): RevealHandChoice => ({
  hand_owner: owner,
  source_id: DURESS,
  exposure: "Revealed",
  chosen_card_fate: { type: "Discard" },
});

const bat: RevealHandChoice = {
  hand_owner: 1,
  source_id: BAT,
  exposure: "LookedAt",
  chosen_card_fate: { type: "MoveTo", data: { zone: "Exile" } },
};

const cardsOf = (kind: "eligible" | "ineligible" | "hidden") =>
  document.querySelectorAll(`[data-reveal-card="${kind}"]`);

describe("hand choice from a revealed or looked-at hand", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0, playerNames: new Map([[1, "Ana"]]) });
  });
  afterEach(() => {
    cleanup();
    useMultiplayerStore.setState({ playerNames: new Map() });
  });

  it("Duress shows all seven cards, offers only Shock and discards it", () => {
    show(1, [SHOCK], duress());
    render(<CardChoiceModal />);

    expect(screen.getByText("Ana's hand")).toBeInTheDocument();
    expect(screen.getByText("Duress: choose a card to discard")).toBeInTheDocument();
    expect(cardsOf("eligible")).toHaveLength(1);
    expect(cardsOf("ineligible")).toHaveLength(6);
    expect(cardsOf("hidden")).toHaveLength(0);
    expect(screen.getAllByTitle("Can't be chosen")).toHaveLength(6);
    expect(screen.getByRole("img", { name: "Llanowar Elves" })).toBeInTheDocument();

    const confirm = screen.getByRole("button", { name: "Discard" });
    expect(confirm).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Shock" }));
    fireEvent.click(screen.getByRole("button", { name: "Discard Shock" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [SHOCK] } });
  });

  it("Duress that misses still shows the hand and continues", () => {
    show(1, [], duress());
    render(<CardChoiceModal />);

    expect(screen.getByText("Duress: no card can be chosen")).toBeInTheDocument();
    expect(cardsOf("ineligible")).toHaveLength(7);
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [] } });
  });

  it("names the chooser's own hand when they target themselves", () => {
    show(0, [SHOCK], duress(0));
    render(<CardChoiceModal />);

    expect(screen.getByText("Your hand")).toBeInTheDocument();
    expect(cardsOf("ineligible")).toHaveLength(6);
  });

  it("Deep-Cavern Bat is a private look that may exile a nonland card", () => {
    show(1, [SHOCK, ELVES], bat, { optional: true });
    render(<CardChoiceModal />);

    expect(
      screen.getByText("Deep-Cavern Bat: you may choose a card to exile · Only you see these cards"),
    ).toBeInTheDocument();
    expect(cardsOf("eligible")).toHaveLength(2);
    expect(cardsOf("ineligible")).toHaveLength(5);

    fireEvent.click(screen.getByRole("button", { name: "Llanowar Elves" }));
    fireEvent.click(screen.getByRole("button", { name: "Exile Llanowar Elves" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [ELVES] } });

    dispatchMock.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "Decline" }));
    expect(dispatchMock).toHaveBeenCalledWith({ type: "SelectCards", data: { cards: [] } });
  });

  it("draws a card the viewer has not seen as a back, keeping the hand size", () => {
    show(1, [SHOCK], duress(), { hidden: [17] });
    render(<CardChoiceModal />);

    expect(cardsOf("hidden")).toHaveLength(1);
    expect(screen.getByLabelText("A card you haven't seen")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: "Forest" })).not.toBeInTheDocument();
  });
});

describe("dig destinations", () => {
  beforeEach(() => {
    dispatchMock.mockClear();
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(cleanup);

  it("names Siphon Insight and says its kept card goes into exile, not into a hand", () => {
    const top = buildGameObject({ id: 42, card_id: 42, name: "Lightning Bolt", zone: "Library", owner: 1 });
    const siphon = buildGameObject({ id: 60, card_id: 60, name: "Siphon Insight", zone: "Stack", owner: 0 });
    const waitingFor: WaitingFor = {
      type: "DigChoice",
      data: {
        player: 0,
        library_owner: 1,
        source_id: 60,
        cards: [42],
        keep_count: 1,
        up_to: false,
        selectable_cards: [42],
        kept_destination: "Exile",
        rest_destination: "Library",
      },
    } as WaitingFor;
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, library: [42] })],
      objects: { 42: top, 60: siphon },
      waiting_for: waitingFor,
      next_object_id: 100,
    });
    useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
    render(<CardChoiceModal />);

    expect(screen.getByText("Siphon Insight")).toBeInTheDocument();
    expect(screen.getByText(/into exile/)).toBeInTheDocument();
    expect(screen.queryByText(/into your hand/)).not.toBeInTheDocument();
  });
});
