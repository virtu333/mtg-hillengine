import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import type { GameObject, GameState, WaitingFor } from "../../../adapter/types.ts";
import { unwrapClientGameState } from "../../../adapter/types.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { Battlefield } from "../Battlefield.tsx";
import { useTableStore } from "../tableStore.ts";
import actOfTreason from "./fixtures/card-states/act-of-treason.json";
import disfigureOnCounters from "./fixtures/card-states/disfigure-on-counters.json";
import elementalAppeal from "./fixtures/card-states/elemental-appeal.json";
import floodpitsDrowner from "./fixtures/card-states/floodpits-drowner.json";
import flyingUntilCombat from "./fixtures/card-states/flying-until-combat.json";
import giantGrowth from "./fixtures/card-states/giant-growth.json";
import pressForAnswers from "./fixtures/card-states/press-for-answers.json";
import snakeskinVeil from "./fixtures/card-states/snakeskin-veil.json";
import teferisProtection from "./fixtures/card-states/teferis-protection.json";
import turnToFrog from "./fixtures/card-states/turn-to-frog.json";
import unholyStrength from "./fixtures/card-states/unholy-strength.json";
import warpOwn from "./fixtures/card-states/warp-own.json";
import warpTheirs from "./fixtures/card-states/warp-theirs.json";

/*
 * Card states on the team table, from states the engine wrote while playing
 * the real cards (crates/engine/tests/integration/team_card_states.rs; rerun
 * it with TEAM_TABLE_FIXTURES=<this fixtures dir> to refresh them). Each test
 * checks what the player sees on the card, not how it is worked out.
 */

const priority = { type: "Priority", data: { player: 0 } } as unknown as WaitingFor;

/** Puts the engine's state in the store as the client receives it. */
function load(wire: unknown): GameState {
  const state = unwrapClientGameState(wire);
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: state.waiting_for ?? priority, legalActions: [] });
  return state;
}

function cardNamed(container: HTMLElement, name: string): HTMLElement {
  const cards = [...container.querySelectorAll<HTMLElement>(`.tt-card[aria-label="${name}"]`)];
  expect(cards, name).toHaveLength(1);
  return cards[0];
}

function side(playerId: number) {
  const view = render(<Battlefield near={0} far={1} stageWidth={1600} sideInset={200} />);
  return { ...view, container: view.container.querySelector<HTMLElement>(`[data-side="${playerId === 0 ? "near" : "far"}"]`)! };
}

afterEach(() => {
  cleanup();
  useGameStore.setState({ gameState: null, waitingFor: null });
  useTableStore.getState().reset();
});

describe("team table card states, from real engine states", () => {
  it("draws a warped creature as leaving, with no tag, for both players", () => {
    for (const [wire, viewer] of [[warpOwn, 0], [warpTheirs, 1]] as const) {
      load(wire);
      const { container } = side(0);
      const riddler = cardNamed(container, "Quantum Riddler");
      expect(riddler.querySelector(".tt-glint"), `viewer ${viewer}`).not.toBeNull();
      expect(riddler.querySelector(".tt-mist")).not.toBeNull();
      expect(riddler.querySelector(".tt-tags")).toBeNull();
      // It came in this turn on its controller's turn: it can't attack yet.
      expect(riddler.classList.contains("tt-sick")).toBe(true);
      fireEvent.mouseEnter(riddler);
      expect(useTableStore.getState().peekNote.join(" ")).toMatch(/exile Quantum Riddler/);
      cleanup();
    }
  });

  it("draws a token exiled at the end step as leaving", () => {
    load(elementalAppeal);
    const { container } = side(0);
    const token = cardNamed(container, "Elemental");
    expect(token.querySelector(".tt-mist")).not.toBeNull();
    expect(token.querySelector(".tt-tags")).toBeNull();
  });

  it("fills in and rings a P/T that goes back at the end of the turn, and grows it for +3", () => {
    load(giantGrowth);
    const { container } = side(0);
    const pt = cardNamed(container, "Grizzly Bears").querySelector(".tt-pt")!;
    expect(pt.textContent).toBe("5/5");
    expect(pt.classList.contains("tt-brief")).toBe(true);
    expect(pt.classList.contains("tt-big")).toBe(true);
    expect([...pt.querySelectorAll("span")].map((s) => s.className)).toEqual(["fup", "fup"]);
  });

  // Outside review of PR 140: a 2/2 with three +1/+1 counters shrunk to 3/3
  // by Disfigure filled green, since 3 is above the printed 2.
  it("fills a this-turn shrink red even when the creature is still above its printed size", () => {
    load(disfigureOnCounters);
    const { container } = side(1);
    const pt = cardNamed(container, "Grizzly Bears").querySelector(".tt-pt")!;
    expect(pt.textContent).toBe("3/3");
    expect(pt.classList.contains("tt-brief")).toBe(true);
    expect(pt.classList.contains("tt-big")).toBe(false);
    expect([...pt.querySelectorAll("span")].map((s) => s.className)).toEqual(["fdown", "fdown"]);
  });

  it("keeps the lasting color when this turn's effects net out", () => {
    // Disfigure's state, with this turn's change made zero: the counters still lift it above printed.
    const wire = structuredClone(disfigureOnCounters) as { derived: { this_turn_changes: Record<string, Record<string, unknown>> } };
    for (const change of Object.values(wire.derived.this_turn_changes)) Object.assign(change, { power_change: 0, toughness_change: 0 });
    load(wire);
    const { container } = side(1);
    const pt = cardNamed(container, "Grizzly Bears").querySelector(".tt-pt")!;
    expect(pt.classList.contains("tt-brief")).toBe(true);
    expect([...pt.querySelectorAll("span")].map((s) => s.className)).toEqual(["up", "up"]);
  });

  it("says a keyword granted until end of combat ends with combat", () => {
    load(flyingUntilCombat);
    const { container } = side(0);
    const titles = [...cardNamed(container, "Grizzly Bears").querySelectorAll<HTMLElement>(".tt-abc")].map((c) => c.title);
    expect(titles).toContain("Flying until the end of combat");
    expect(titles).toContain("Trample until the end of the turn");
  });

  it("colors a lasting change from an Aura without the fill or the ring", () => {
    load(unholyStrength);
    const { container } = side(0);
    const pt = cardNamed(container, "Grizzly Bears").querySelector(".tt-pt")!;
    expect(pt.textContent).toBe("4/3");
    expect(pt.classList.contains("tt-brief")).toBe(false);
    expect([...pt.querySelectorAll("span")].map((s) => s.className)).toEqual(["up", "up"]);
  });

  it("shows the owner's sleeve on a stolen creature and says it goes back", () => {
    load(actOfTreason);
    const { container } = side(0);
    const bears = cardNamed(container, "Grizzly Bears");
    expect(bears.querySelector(".tt-sleeve")).not.toBeNull();
    // The opponent owns it: their sleeve, not yours.
    expect(bears.querySelector(".tt-sleeve-near")).toBeNull();
    // It goes back at the end of the turn: the violet edge, but no mist (it isn't leaving).
    expect(bears.querySelector(".tt-glint")).not.toBeNull();
    expect(bears.querySelector(".tt-mist")).toBeNull();
    fireEvent.mouseEnter(bears);
    expect(useTableStore.getState().peekNote.join(" ")).toMatch(/goes back at the end of the turn/);
  });

  it("draws Snakeskin Veil's counter as a coin and its hexproof as a lattice and a brief coin", () => {
    load(snakeskinVeil);
    const { container } = side(0);
    const bears = cardNamed(container, "Grizzly Bears");
    expect([...bears.querySelectorAll(".tt-coin")].map((c) => c.textContent)).toEqual(["+1"]);
    expect(bears.querySelector(".tt-hexl")).not.toBeNull();
    const abilities = [...bears.querySelectorAll(".tt-abc")];
    expect(abilities).toHaveLength(1);
    expect(abilities[0].classList.contains("tt-brief")).toBe(true);
    expect(abilities[0].querySelector(".ms-ability-hexproof")).not.toBeNull();
    // The counter's +1/+1 lasts: colored, not filled.
    expect(bears.querySelector(".tt-pt")!.classList.contains("tt-brief")).toBe(false);
  });

  it("shades the text box of a creature turned into a Frog", () => {
    load(turnToFrog);
    const { container } = side(1);
    const frog = cardNamed(container, "Grizzly Bears");
    expect(frog.querySelector(".tt-mute")).not.toBeNull();
    const pt = frog.querySelector(".tt-pt")!;
    expect(pt.textContent).toBe("1/1");
    expect(pt.classList.contains("tt-brief")).toBe(true);
  });

  it("marks a tapped creature that skips its next untap step", () => {
    load(pressForAnswers);
    const { container } = side(1);
    const bears = cardNamed(container, "Grizzly Bears");
    expect(bears.classList.contains("tt-tapped")).toBe(true);
    expect(bears.querySelector(".tt-coin-lock .ms-untap")).not.toBeNull();
  });

  it("draws a phased-out permanent as an afterimage", () => {
    load(teferisProtection);
    const { container } = side(0);
    expect(cardNamed(container, "Grizzly Bears").classList.contains("tt-phased")).toBe(true);
  });

  it("taps a stunned creature and shows its stun coin; the new creature can't attack yet", () => {
    load(floodpitsDrowner);
    const theirs = side(1);
    const stunned = cardNamed(theirs.container, "Grizzly Bears");
    expect(stunned.classList.contains("tt-tapped")).toBe(true);
    expect(stunned.querySelector(".tt-coin-stun .ms-counter-stun")).not.toBeNull();
    theirs.unmount();
    const mine = side(0);
    expect(cardNamed(mine.container, "Floodpits Drowner").classList.contains("tt-sick")).toBe(true);
  });
});

function forest(id: number, tapped = false): GameObject {
  return buildGameObject({
    id,
    card_id: id,
    name: "Forest",
    zone: "Battlefield",
    controller: 0,
    owner: 0,
    tapped,
    card_types: { supertypes: ["Basic"], core_types: ["Land"], subtypes: ["Forest"] },
  }) as GameObject;
}

function lands(objects: GameObject[]): void {
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: priority,
    objects: Object.fromEntries(objects.map((o) => [o.id, o])),
    battlefield: objects.map((o) => o.id),
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor: priority, legalActions: [] });
}

describe("team table land piles", () => {
  it("fans up to three copies under the top card and keeps the count", () => {
    lands([forest(1), forest(2), forest(3), forest(4), forest(5)]);
    const { container, getByText } = side(0);
    const pile = cardNamed(container, "Forest");
    expect(pile.querySelectorAll(".tt-und")).toHaveLength(3);
    expect(getByText("×5")).toBeInTheDocument();
  });

  it("puts tapped copies in their own sideways fan", () => {
    lands([forest(1), forest(2, true), forest(3, true)]);
    const { container } = side(0);
    const piles = [...container.querySelectorAll<HTMLElement>('.tt-card[aria-label="Forest"]')];
    expect(piles.map((p) => [p.classList.contains("tt-tapped"), p.querySelectorAll(".tt-und").length])).toEqual([
      [false, 0],
      [true, 1],
    ]);
  });

  it("lifts the copies a payment will tap without moving the pile", () => {
    lands([forest(1), forest(2), forest(3), forest(4)]);
    useTableStore.getState().setPayIds(new Set([3, 4]));
    const { container } = side(0);
    // Still one pile: hovering a hand card must not reflow the row under the pointer.
    const pile = cardNamed(container, "Forest");
    expect(pile.classList.contains("tt-pay")).toBe(false);
    expect([...pile.querySelectorAll(".tt-und")].map((u) => u.classList.contains("tt-und-pay"))).toEqual([true, true, false]);
  });

  it("lifts the whole pile when the payment taps all of it", () => {
    lands([forest(1), forest(2)]);
    useTableStore.getState().setPayIds(new Set([1, 2]));
    const { container } = side(0);
    const pile = cardNamed(container, "Forest");
    expect(pile.classList.contains("tt-pay")).toBe(true);
    // The ring is drawn again above the pile's copies.
    expect(pile.querySelector(".tt-card-ring")).not.toBeNull();
  });
});
