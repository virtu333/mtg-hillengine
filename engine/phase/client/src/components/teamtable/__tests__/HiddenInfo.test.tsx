import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameObject, GameState, ObjectId, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { knownLibraryTop, knownPileCards } from "../../../viewmodel/knownCards.ts";
import { KnownHand, OpponentHand } from "../Hand.tsx";
import { Piles } from "../Plates.tsx";
import { StackColumn } from "../StackColumn.tsx";

/**
 * What the team table draws of the opponent's hidden piles: only the
 * identities the engine projected to this viewer, placed where they are.
 */

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(() => Promise.resolve()),
}));

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

function obj(id: ObjectId, name: string, zone: GameObject["zone"], visible: boolean, owner = 1): GameObject {
  return buildGameObject({ id, card_id: id, name, zone, owner, controller: owner, display_visible_to_viewer: visible });
}

function show(extra: Partial<GameState>, waitingFor: WaitingFor = priority) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
  return state;
}

beforeEach(() => {
  useMultiplayerStore.setState({ activePlayerId: 0, actionPending: false });
});
afterEach(() => {
  cleanup();
});

describe("known cards in hidden piles", () => {
  it("lists the cards this viewer knows, in pile order, and which everyone saw", () => {
    const state = show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: [1, 2, 3], library: [4, 5] })],
      objects: {
        1: obj(1, "Shock", "Hand", true),
        2: obj(2, "Hidden card", "Hand", false),
        3: obj(3, "Forest", "Hand", true),
        4: obj(4, "Hidden card", "Library", false),
        5: obj(5, "Island", "Library", true),
      },
      public_revealed_cards: [3],
    });

    expect(knownPileCards(state, 1, "hand")).toEqual([
      { id: 1, index: 0, shared: false, shownNow: false },
      { id: 3, index: 2, shared: true, shownNow: false },
    ]);
    // A known card deeper in the library is not the top.
    expect(knownLibraryTop(state, 1)).toBeNull();
    expect(knownPileCards(state, 1, "library")).toEqual([{ id: 5, index: 1, shared: false, shownNow: false }]);
  });

  it("draws known cards in the opponent's hand face up and the rest as backs", () => {
    show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: [1, 2, 3] })],
      objects: {
        1: obj(1, "Shock", "Hand", true),
        2: obj(2, "Hidden card", "Hand", false),
        3: obj(3, "Forest", "Hand", true),
      },
    });
    const { container } = render(<><OpponentHand playerId={1} /><KnownHand playerId={1} /></>);

    // Every card you know is named in full beside the backs; the rest aren't mentioned.
    expect([...container.querySelectorAll(".tt-open > *")].map((n) => n.textContent)).toEqual(["Shock", "Forest"]);
    const slots = [...container.querySelectorAll(".tt-back")];
    expect(slots).toHaveLength(3);
    expect(slots.map((slot) => slot.getAttribute("data-known-card"))).toEqual(["Shock", null, "Forest"]);
    expect(screen.getByLabelText("Shock, in their hand")).toBeInTheDocument();
    expect(container.textContent).not.toContain("Hidden card");
    // Slots are keyed by position, never by card.
    expect(slots.map((slot) => slot.getAttribute("data-motion-key"))).toEqual([
      "back:1:0",
      "back:1:1",
      "back:1:2",
    ]);
  });

  it("lays a top only this viewer saw (Mishra's Bauble) face up on the library, marked private", () => {
    show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, library: [4, 5, 6] })],
      objects: {
        4: obj(4, "Lightning Bolt", "Library", true),
        5: obj(5, "Hidden card", "Library", false),
        6: obj(6, "Hidden card", "Library", false),
      },
    });
    render(<Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />);

    const library = screen.getByRole("button", {
      name: "Their library, 3 cards, Lightning Bolt on top, only you see it",
    });
    expect(library.classList.contains("tt-private")).toBe(true);
    expect(library.getAttribute("data-known-top")).toBe("Lightning Bolt");
  });

  it("shows a public top (Courser of Kruphix) without the private mark", () => {
    show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, library: [4, 5] })],
      objects: {
        4: obj(4, "Forest", "Library", true),
        5: obj(5, "Hidden card", "Library", false),
      },
      revealed_cards: [4],
    });
    render(<Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />);

    const library = screen.getByRole("button", { name: "Their library, 2 cards, Forest on top" });
    expect(library.classList.contains("tt-private")).toBe(false);
  });

  it("shows a top both players watched go there (Subtlety) without the private mark", () => {
    const sailor = { ...obj(4, "Spectral Sailor", "Library", true), display_known_to_every_seat: true };
    const state = show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, library: [4, 5] })],
      objects: { 4: sailor, 5: obj(5, "Hidden card", "Library", false) },
    });
    expect(knownPileCards(state, 1, "library")).toEqual([{ id: 4, index: 0, shared: true, shownNow: false }]);
    render(<Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />);

    const library = screen.getByRole("button", { name: "Their library, 2 cards, Spectral Sailor on top" });
    expect(library.classList.contains("tt-private")).toBe(false);
  });

  it("keeps the library a plain count when no top is known", () => {
    show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, library: [4, 5] })],
      objects: {
        4: obj(4, "Hidden card", "Library", false),
        5: obj(5, "Island", "Library", true),
      },
    });
    render(<Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />);

    expect(screen.getByRole("button", { name: "Their library, 2 cards" })).toBeInTheDocument();
  });

  it.each([
    [
      "a target (Ghost Vacuum)",
      {
        type: "TargetSelection",
        data: {
          player: 0,
          target_slots: [],
          selection: { current_slot: 0, current_legal_targets: [{ Object: 7 }, { Object: 8 }] },
        },
      },
    ],
    [
      "a card to copy (Superior Spider-Man)",
      { type: "CopyTargetChoice", data: { player: 0, source_id: 30, valid_targets: [7, 8], purpose: { type: "BecomeCopy" } } },
    ],
  ])("rings each graveyard holding %s", (_label, prompt) => {
    const targeting = prompt as unknown as WaitingFor;
    show(
      {
        players: [buildPlayer({ id: 0, graveyard: [8] }), buildPlayer({ id: 1, graveyard: [7, 9] })],
        objects: {
          7: obj(7, "Bloodghast", "Graveyard", true),
          8: obj(8, "Gurmag Angler", "Graveyard", true, 0),
          9: obj(9, "Lightning Bolt", "Graveyard", true),
        },
      },
      targeting,
    );
    render(
      <>
        <Piles playerId={0} whose="Your" top={0} onView={vi.fn()} />
        <Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />
      </>,
    );

    const theirs = screen.getByRole("button", { name: "Their graveyard, 2 cards, 1 you can choose" });
    const yours = screen.getByRole("button", { name: "Your graveyard, 1 cards, 1 you can choose" });
    expect(theirs.classList.contains("tt-tgt")).toBe(true);
    expect(yours.classList.contains("tt-tgt")).toBe(true);
  });
});

describe("known cards in a rehearsal", () => {
  const rehearsal = { match_type: "Bo1", assist: "Rehearsal" } as unknown as GameState["match_config"];

  it("draws only what is revealed right now in the opponent's hand", () => {
    show({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: [1, 2] })],
      objects: {
        1: obj(1, "Shock", "Hand", true),
        2: obj(2, "Forest", "Hand", true),
      },
      // Shock was seen with Duress earlier; Forest is revealed right now.
      public_revealed_cards: [1],
      revealed_cards: [2],
      match_config: rehearsal,
    });
    const { container } = render(<OpponentHand playerId={1} />);

    const slots = [...container.querySelectorAll(".tt-back")];
    expect(slots.map((slot) => slot.getAttribute("data-known-card"))).toEqual([null, "Forest"]);
  });

  it("drops a top only you saw from the pile but keeps a public one", () => {
    show({
      players: [buildPlayer({ id: 0, library: [6] }), buildPlayer({ id: 1, library: [4, 5] })],
      objects: {
        4: obj(4, "Lightning Bolt", "Library", true),
        5: obj(5, "Hidden card", "Library", false),
        6: obj(6, "Forest", "Library", true, 0),
      },
      revealed_cards: [6],
      match_config: rehearsal,
    });
    render(
      <>
        <Piles playerId={0} whose="Your" top={0} onView={vi.fn()} />
        <Piles playerId={1} whose="Their" top={0} onView={vi.fn()} />
      </>,
    );

    expect(screen.getByRole("button", { name: "Their library, 2 cards" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Your library, 1 cards, Forest on top" })).toBeInTheDocument();
  });

  it("keeps your own top on the pile while you may look at it (Bolas's Citadel)", () => {
    show({
      players: [buildPlayer({ id: 0, library: [6, 7], can_look_at_top_of_library: true }), buildPlayer({ id: 1 })],
      objects: {
        6: obj(6, "Thoughtseize", "Library", true, 0),
        7: obj(7, "Hidden card", "Library", false, 0),
      },
      match_config: rehearsal,
    });
    render(<Piles playerId={0} whose="Your" top={0} onView={vi.fn()} />);

    expect(
      screen.getByRole("button", { name: "Your library, 2 cards, Thoughtseize on top, only you see it" }),
    ).toBeInTheDocument();
  });
});

describe("stack lines", () => {
  it("says what an ability does and what it targets", () => {
    show({
      objects: { 8: obj(8, "Ghost Vacuum", "Battlefield", true, 0) },
      stack: [
        {
          id: 50,
          source_id: 8,
          controller: 0,
          kind: { type: "ActivatedAbility", data: { source_id: 8, ability: {} } },
        },
      ] as unknown as GameState["stack"],
      derived: {
        stack_entry_details: {
          "50": {
            source_name: "Ghost Vacuum",
            kind_label: "Activated ability",
            ability_description: "Exile target card from a graveyard.",
            targets: [{ target: { Object: 77 }, label: "Bloodghast" }],
          },
        },
      } as unknown as GameState["derived"],
    });
    const { container } = render(<StackColumn top={150} near={0} nameOf={(p) => (p === 0 ? "You" : "Ana")} />);

    // The whole text, and the target beside it: nothing is shortened on the top entry.
    expect(container.textContent).toContain("Exile target card from a graveyard.");
    expect(container.textContent).toContain("targets Bloodghast");
  });
});
