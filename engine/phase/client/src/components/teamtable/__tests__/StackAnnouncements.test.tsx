import { cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { GameState, StackEntry, StackEntryDisplay, WaitingFor } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { renderDescription } from "../../../utils/description.ts";
import { announcedFacts } from "../castFacts.ts";
import { buildObjectMarks, plateDelayedTriggers } from "../objectMarks.ts";
import { choiceSummary } from "../resolving.ts";
import { StackColumn } from "../StackColumn.tsx";
import { useTargetArt } from "../stackHighlights.ts";
import { useTableStore } from "../tableStore.ts";
import { unlessPaymentTitle } from "../../modal/unlessPaymentTitle.ts";

vi.mock("../../../game/dispatch.ts", () => ({
  dispatchAction: vi.fn(() => Promise.resolve()),
}));

const priority = { type: "Priority", data: { player: 1 } } as unknown as WaitingFor;

function show(waitingFor: WaitingFor, extra: Partial<GameState> = {}) {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    ...extra,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor, legalActions: [] });
}

function spellOnStack(id: number, name: string, detail: Partial<StackEntryDisplay>, extra: Partial<GameState> = {}) {
  const spell = buildGameObject({ id, card_id: id, zone: "Stack", name, controller: 0, owner: 0 });
  show(priority, {
    objects: { [id]: spell },
    stack: [{ id, source_id: id, controller: 0, kind: { type: "Spell", data: { card_id: id } } }],
    derived: {
      stack_entry_details: {
        [String(id)]: { source_name: name, kind_label: "Spell", ...detail } as StackEntryDisplay,
      },
    } as GameState["derived"],
    ...extra,
  });
}

const nameOf = (p: number) => (p === 0 ? "Sam" : "Alex");

describe("team table: what a cast announces", () => {
  beforeEach(() => {
    useMultiplayerStore.setState({ activePlayerId: 1, actionPending: false });
  });
  afterEach(() => {
    cleanup();
  });

  it("says a Burst Lightning was kicked", () => {
    spellOnStack(5, "Burst Lightning", {
      targets: [{ target: { Object: 9 }, label: "Grizzly Bears" }],
      paid: [
        { type: "ManaSpent", data: { amount: 5 } },
        { type: "Kicked", data: { count: 1 } },
        { type: "AdditionalCostPaid" },
      ],
    });
    render(<StackColumn top={150} near={1} nameOf={nameOf} />);
    expect(screen.getByText("Sam · kicked")).toBeInTheDocument();
    expect(screen.getByText("Grizzly Bears")).toBeInTheDocument();
  });

  // What waits under the top is one line, and that line has to carry the same
  // facts the big entry shows: who, what was announced, what it targets.
  it("keeps the announcement and the target of a spell waiting under another", () => {
    const spell = (id: number, name: string) => buildGameObject({ id, card_id: id, zone: "Stack", name, controller: 0, owner: 0 });
    show(priority, {
      objects: { 5: spell(5, "Burst Lightning"), 6: spell(6, "Opt"), 9: buildGameObject({ id: 9, card_id: 9, zone: "Battlefield", name: "Grizzly Bears", controller: 1, owner: 1 }) },
      stack: [5, 6].map((id) => ({ id, source_id: id, controller: 0, kind: { type: "Spell", data: { card_id: id } } })) as unknown as StackEntry[],
      derived: {
        stack_entry_details: {
          5: { source_name: "Burst Lightning", kind_label: "Spell", targets: [{ target: { Object: 9 }, label: "Grizzly Bears" }], paid: [{ type: "Kicked", data: { count: 1 } }] },
          6: { source_name: "Opt", kind_label: "Spell" },
        },
      } as unknown as GameState["derived"],
    });
    render(<StackColumn top={150} near={1} nameOf={nameOf} />);
    const waiting = screen.getByRole("button", { name: "Burst Lightning" });
    expect(waiting).toHaveTextContent("kicked");
    expect(waiting).toHaveAttribute("aria-description", "Sam · kicked · targets Grizzly Bears");
  });

  // An equip is neither a spell nor an activated ability to the engine, and a
  // Food has left the board by the time its ability is on the stack.
  it("marks the target of an equip and of an ability whose source is gone", () => {
    const board = (id: number, name: string) => buildGameObject({ id, card_id: id, zone: "Battlefield", name, controller: 0, owner: 0 });
    show(priority, {
      objects: { 7: board(7, "Bonesplitter"), 9: board(9, "Grizzly Bears") },
      stack: [
        { id: 30, source_id: 8, controller: 0, kind: { type: "ActivatedAbility", data: { source_id: 8, ability: {} } } },
        { id: 31, source_id: 7, controller: 0, kind: { type: "KeywordAction", data: { action: { type: "Equip", data: { equipment: 7, target_creature: 9 } } } } },
      ] as unknown as StackEntry[],
      derived: {
        stack_entry_details: {
          30: { source_name: "Food", kind_label: "Activated", ability_description: "Gain 3 life.", targets: [{ target: { Player: 0 }, label: "Player 0" }] },
          31: { source_name: "Bonesplitter", kind_label: "Equip", targets: [{ target: { Object: 9 }, label: "Grizzly Bears" }] },
        },
      } as unknown as GameState["derived"],
    });
    const { result } = renderHook(() => useTargetArt());
    expect(result.current.objects.get(9)?.map((aim) => aim.obj?.name)).toEqual(["Bonesplitter"]);
    expect(result.current.players.get(0)?.map((aim) => aim.detail?.source_name)).toEqual(["Food"]);

    render(<StackColumn top={150} near={1} nameOf={nameOf} />);
    fireEvent.mouseEnter(screen.getByRole("button", { name: "Food" }));
    expect(useTableStore.getState().peekName).toBe("Food");
    expect(useTableStore.getState().peekNote).toEqual(["Gain 3 life.", "Targets Sam."]);
  });

  it("names evoke, X, gift, bargain and replicate", () => {
    expect(announcedFacts({
      source_name: "Deceit", kind_label: "Spell",
      paid: [{ type: "CastVariant", data: { variant: "Evoke", label: "evoked" } }],
    })).toEqual(["evoked"]);
    expect(announcedFacts({
      source_name: "Wrath of the Skies", kind_label: "Spell",
      paid: [{ type: "XValue", data: { value: 2 } }, { type: "ManaSpent", data: { amount: 4 } }],
    })).toEqual(["X=2"]);
    expect(announcedFacts({
      source_name: "Into the Flood Maw", kind_label: "Spell",
      paid: [{ type: "AdditionalCostPaid" }, { type: "AdditionalCost", data: { origin: "Gift", count: 1, label: "gift promised" } }],
    })).toEqual(["gift promised"]);
    expect(announcedFacts({
      source_name: "Torch the Tower", kind_label: "Spell",
      paid: [{ type: "AdditionalCost", data: { origin: "Bargain", count: 1, label: "bargained" } }],
    })).toEqual(["bargained"]);
    expect(announcedFacts({
      source_name: "Consign to Memory", kind_label: "Spell",
      paid: [{ type: "AdditionalCost", data: { origin: "Replicate", count: 2, label: "replicated ×2" } }],
    })).toEqual(["replicated ×2"]);
    expect(announcedFacts({
      source_name: "Quantum Riddler", kind_label: "Spell",
      paid: [{ type: "CastVariant", data: { variant: "Warp", label: "warped" } }],
    })).toEqual(["warped"]);
  });

  it("lists chosen modes under the spell and marks one still being cast", () => {
    spellOnStack(5, "Three Steps Ahead", {
      is_pending: true,
      selected_mode_labels: ["Counter target spell.", "Draw two cards, then discard a card."],
    });
    render(<StackColumn top={150} near={1} nameOf={nameOf} />);
    expect(screen.getByText("Sam · being cast")).toBeInTheDocument();
    expect(screen.getByText("Counter target spell.")).toBeInTheDocument();
    expect(screen.getByText("Draw two cards, then discard a card.")).toBeInTheDocument();
  });

  it("keeps a resolving spell in view while its controller chooses", () => {
    const stockUp = buildGameObject({ id: 21, card_id: 21, zone: "Stack", name: "Stock Up", controller: 0, owner: 0 });
    const dig = {
      type: "DigChoice",
      data: { player: 0, cards: [0, 0, 0, 0, 0], keep_count: 2 },
    } as unknown as WaitingFor;
    show(dig, {
      objects: { 21: stockUp },
      stack: [],
      resolving_stack_entry: { id: 21, source_id: 21, controller: 0, kind: { type: "Spell", data: { card_id: 21 } } },
    });
    render(<StackColumn top={150} near={1} nameOf={nameOf} />);
    expect(screen.getByText("Sam · resolving · choosing 2 of 5")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stock Up" })).toBeInTheDocument();
    expect(choiceSummary({ type: "UnlessPayment", data: {} } as unknown as WaitingFor)).toBe("deciding whether to pay");
  });

  it("drops a rules citation from a synthesized trigger's text", () => {
    expect(renderDescription("CR 702.74a: When this permanent enters, if its evoke cost was paid, sacrifice it.", "Solitude"))
      .toBe("When this permanent enters, if its evoke cost was paid, sacrifice it.");
  });
});

describe("unless-payment title", () => {
  const t = ((key: string, vars: Record<string, string>) =>
    key === "gamePage.unlessPayment.counterTitle"
      ? `${vars.source}: pay, or ${vars.target} is countered`
      : `${vars?.effect} Unless You Pay`) as never;
  const objects = {
    3: buildGameObject({ id: 3, name: "Colorstorm Stallion" }),
    4: buildGameObject({ id: 4, name: "Shock", zone: "Stack" }),
  };

  it("names the ward creature and the spell it counters", () => {
    const data = {
      player: 0,
      cost: { type: "Mana", cost: { type: "Cost", shards: [], generic: 1 } },
      pending_effect: { source_id: 3, effect: { type: "Counter" }, targets: [{ Object: 4 }] },
    } as unknown as Extract<WaitingFor, { type: "UnlessPayment" }>["data"];
    expect(unlessPaymentTitle(data, objects, "Counter Unless You Pay", t)).toBe("Colorstorm Stallion: pay, or Shock is countered");
  });

  it("names an ability by its source when ward answers one", () => {
    const data = {
      player: 0,
      cost: { type: "Mana", cost: { type: "Cost", shards: [], generic: 1 } },
      pending_effect: { source_id: 3, effect: { type: "Counter" }, targets: [{ Object: 70 }] },
    } as unknown as Extract<WaitingFor, { type: "UnlessPayment" }>["data"];
    const stack = [{
      id: 70, source_id: 8, controller: 1,
      kind: { type: "ActivatedAbility", data: { source_id: 8, ability: {} } },
    }] as unknown as StackEntry[];
    const withSource = { ...objects, 8: buildGameObject({ id: 8, name: "Prodigal Pyromancer" }) };
    expect(unlessPaymentTitle(data, withSource, "Counter Unless You Pay", t, stack))
      .toBe("Colorstorm Stallion: pay, or Prodigal Pyromancer's ability is countered");
  });

  it("does not add 'Unless You Pay' to a full sentence", () => {
    const data = {
      player: 0,
      cost: { type: "Mana", cost: { type: "Cost", shards: [], generic: 3 } },
      pending_effect: { source_id: 3, effect: { type: "Tap" }, targets: [] },
      effect_description: "Tap target creature unless its controller pays {3}.",
    } as unknown as Extract<WaitingFor, { type: "UnlessPayment" }>["data"];
    expect(unlessPaymentTitle(data, objects, "Tap target creature unless its controller pays {3}.", t))
      .toBe("Colorstorm Stallion: Tap target creature unless its controller pays {3}.");
  });
});

describe("team table: delayed triggers", () => {
  const riddler = buildGameObject({ id: 31, name: "Quantum Riddler", zone: "Battlefield", controller: 0, owner: 0 });
  const pact = buildGameObject({ id: 32, name: "Summoner's Pact", zone: "Graveyard", controller: 0, owner: 0 });
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    objects: { 31: riddler, 32: pact },
    derived: {
      delayed_triggers: [
        {
          source_name: "Quantum Riddler",
          controller: 0,
          objects: [31],
          text: "At the beginning of the next end step, exile Quantum Riddler (warp: it can be cast from exile on a later turn).",
          label: "Exile at end step",
        },
        {
          source_name: "Summoner's Pact",
          controller: 0,
          text: "At the beginning of Sam's next upkeep, pay {2}{G}{G}, or lose the game.",
          label: "Pay {2}{G}{G} at upkeep",
        },
      ],
    } as GameState["derived"],
  });

  it("marks the permanent a delayed trigger will act on", () => {
    const marks = buildObjectMarks(state).get(31);
    expect(marks?.tags).toEqual(["Exile at end step"]);
    expect(marks?.notes[0]).toMatch(/^At the beginning of the next end step, exile Quantum Riddler/);
  });

  it("puts a trigger with no permanent on its controller's plate", () => {
    expect(plateDelayedTriggers(state, 0).map((t) => t.source_name)).toEqual(["Summoner's Pact"]);
    expect(plateDelayedTriggers(state, 1)).toEqual([]);
  });
});
