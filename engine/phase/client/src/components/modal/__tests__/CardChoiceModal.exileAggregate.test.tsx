import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types";
import { useGameStore } from "../../../stores/gameStore";
import { useMultiplayerStore } from "../../../stores/multiplayerStore";
import { gameObjectFactory } from "../../../test/factories/gameObjectFactory";
import { buildPendingCast, gameStateFactory } from "../../../test/factories/gameStateFactory";
import { CardChoiceModal } from "../CardChoiceModal";
import { measureSelection } from "../cardChoice/exileAggregate";

const dispatchMock = vi.fn();
vi.mock("../../../hooks/useGameDispatch", () => ({ useGameDispatch: () => dispatchMock }));

// Nethergoyf's escape (audit C-02): the graveyard cards and their card types.
const GRAVEYARD: Array<[number, string, string[]]> = [
  [124, "Opt", ["Instant"]],
  [125, "Mountain", ["Land"]],
  [126, "Llanowar Elves", ["Creature"]],
  [127, "Shock", ["Instant"]],
  [128, "Mishra's Bauble", ["Artifact"]],
  [129, "Dryad Arbor", ["Land", "Creature"]],
];

function setPrompt(kind: unknown = {
  type: "ExileAggregate",
  zone: "Graveyard",
  measure: "DistinctCardTypes",
  comparator: "GE",
  value: 4,
  filter: { type: "Any" },
}) {
  const choices = GRAVEYARD.map(([id]) => id);
  const waitingFor = {
    type: "PayCost",
    data: {
      player: 0,
      kind,
      choices,
      count: choices.length,
      min_count: 1,
      resume: { type: "Spell", Spell: buildPendingCast() },
    },
  } as unknown as WaitingFor;
  const objects = GRAVEYARD.map(([id, name, core]) => gameObjectFactory.withId(id).build({
    name, owner: 0, controller: 0, zone: "Graveyard",
    card_types: { core_types: core, supertypes: [], subtypes: [] },
  }));
  const state = gameStateFactory.withPlayers({ id: 0, hand: [] }, { id: 1, hand: [] })
    .withObjects(...objects).build({
      waiting_for: waitingFor,
      has_pending_cast: true,
      derived: { unique_authorized_submitter: 0 },
    });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, viewerInteraction: null });
}

function select(name: string) {
  fireEvent.click(screen.getByLabelText(`Loading ${name}`));
}

beforeEach(() => {
  dispatchMock.mockReset();
  useMultiplayerStore.setState({ activePlayerId: 0, isSpectator: false });
});

afterEach(() => {
  cleanup();
  useGameStore.setState({ gameState: null, waitingFor: null, viewerInteraction: null });
});

describe("ExileAggregate cost (Nethergoyf escape)", () => {
  it("counts each card type once across the chosen set", () => {
    setPrompt();
    const objects = useGameStore.getState().gameState!.objects;
    expect(measureSelection(objects, [124, 127], "DistinctCardTypes")).toBe(1);
    expect(measureSelection(objects, [125, 129], "DistinctCardTypes")).toBe(2);
    expect(measureSelection(objects, [124, 126, 128, 129], "DistinctCardTypes")).toBe(4);
  });

  it("draws a picker that confirms only at four card types and can cancel", () => {
    setPrompt();
    render(<CardChoiceModal />);
    expect(screen.getByText("Exile cards from your graveyard")).toBeInTheDocument();
    const confirm = () => screen.getByRole("button", { name: "Exile" });
    expect(confirm()).toBeDisabled();
    select("Opt");
    select("Shock");
    select("Mountain");
    expect(screen.getByText(/2 of 4 card types/)).toBeInTheDocument();
    expect(confirm()).toBeDisabled();
    select("Llanowar Elves");
    expect(confirm()).toBeDisabled();
    select("Mishra's Bauble");
    expect(screen.getByText(/4 of 4 card types/)).toBeInTheDocument();
    fireEvent.click(confirm());
    expect(dispatchMock).toHaveBeenCalledExactlyOnceWith({
      type: "SelectCards",
      data: { cards: [124, 127, 125, 126, 128] },
    });
    dispatchMock.mockReset();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(dispatchMock).toHaveBeenCalledExactlyOnceWith({ type: "CancelCast" });
  });

  it("an unknown cost kind still offers Cancel instead of a blank screen", () => {
    setPrompt({ type: "SomeFutureCost" });
    render(<CardChoiceModal />);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(dispatchMock).toHaveBeenCalledExactlyOnceWith({ type: "CancelCast" });
  });
});
