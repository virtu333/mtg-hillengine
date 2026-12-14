import { describe, expect, it } from "vitest";

import type { GameEvent, GameObject, GameState, StackEntry } from "../../../../adapter/types.ts";
import { buildGameObject, buildObjectMap } from "../../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayers } from "../../../../test/factories/gameStateFactory.ts";
import { movedCount, planMotion } from "../plan.ts";
import { MOVE_MAX_MS, moveDuration, STAGGER_TOTAL_MS, staggerDelay, withinGroup } from "../timing.ts";

const ME = 0;
const THEM = 1;

function card(id: number, zone: GameObject["zone"], owner: number, overrides: Partial<GameObject> = {}): GameObject {
  return buildGameObject({ id, card_id: 1000 + id, zone, owner, controller: owner, name: `Card ${id}`, ...overrides });
}

function state(objects: GameObject[], overrides: Partial<GameState> = {}): GameState {
  return buildGameState({ objects: buildObjectMap(...objects), turn_number: 3, ...overrides });
}

function ability(id: number, sourceId: number, type: "ActivatedAbility" | "TriggeredAbility" = "TriggeredAbility"): StackEntry {
  return {
    id,
    source_id: sourceId,
    controller: ME,
    kind: { type, data: { source_id: sourceId, ability: {} as never } },
  } as StackEntry;
}

function spell(id: number): StackEntry {
  return { id, source_id: id, controller: THEM, kind: { type: "Spell", data: { card_id: 1000 + id } } };
}

function plan(prev: GameState | null, next: GameState, events: GameEvent[] = []) {
  return planMotion({ prev, next, events, viewer: ME });
}

describe("planMotion: when to animate", () => {
  it("doesn't animate the first board it sees", () => {
    expect(plan(null, state([])).animate).toBe(false);
  });

  it("animates an ordinary update in the same turn or the next", () => {
    expect(plan(state([], { turn_number: 3 }), state([], { turn_number: 3 })).animate).toBe(true);
    expect(plan(state([], { turn_number: 3 }), state([], { turn_number: 4 })).animate).toBe(true);
  });

  it("snaps on jumps: a new game, a rewind, a reconnect that skipped turns", () => {
    expect(plan(state([], { game_number: 1 }), state([], { game_number: 2 })).animate).toBe(false);
    expect(plan(state([], { turn_number: 5 }), state([], { turn_number: 4 })).animate).toBe(false);
    expect(plan(state([], { turn_number: 3 }), state([], { turn_number: 6 })).animate).toBe(false);
  });
});

describe("planMotion: cards moving", () => {
  it("plays a land from my hand: from my hand to its own place on the battlefield", () => {
    const prev = state([card(5, "Hand", ME)]);
    const next = state([card(5, "Battlefield", ME)]);
    const p = plan(prev, next);
    expect(p.origins.get(5)).toEqual({ kind: "anchor", anchor: "hand:0" });
    expect(p.destinations.get(5)).toEqual({ kind: "none" });
    expect(p.pileFlights).toEqual([]);
    expect(movedCount(p)).toBe(1);
  });

  it("draws a card for me from my library into my hand", () => {
    const p = plan(state([card(7, "Library", ME)]), state([card(7, "Hand", ME)]));
    expect(p.origins.get(7)).toEqual({ kind: "anchor", anchor: "library:0" });
    expect(p.destinations.get(7)).toEqual({ kind: "anchor", anchor: "hand:0" });
    expect(p.drawnBacks.size).toBe(0);
  });

  it("counts the opponent's draws as backs, not as cards", () => {
    const prev = state([card(20, "Library", THEM), card(21, "Library", THEM), card(22, "Library", THEM)]);
    const next = state([card(20, "Hand", THEM), card(21, "Hand", THEM), card(22, "Library", THEM)]);
    const p = plan(prev, next);
    expect(p.drawnBacks.get(THEM)).toBe(2);
    expect(p.pileFlights).toEqual([]);
  });

  it("flies milled cards from library to graveyard as one group", () => {
    const prev = state([card(30, "Library", ME), card(31, "Library", ME)]);
    const next = state([card(30, "Graveyard", ME), card(31, "Graveyard", ME)]);
    expect(plan(prev, next).pileFlights).toEqual([{ from: "library:0", to: "graveyard:0", ids: [30, 31] }]);
  });

  it("sends a creature that died to its owner's graveyard", () => {
    const prev = state([card(40, "Battlefield", THEM)]);
    const next = state([card(40, "Graveyard", THEM)]);
    const p = plan(prev, next);
    expect(p.origins.get(40)).toEqual({ kind: "none" });
    expect(p.destinations.get(40)).toEqual({ kind: "anchor", anchor: "graveyard:1" });
  });

  it("brings a token out of the card that made it", () => {
    const prev = state([card(50, "Battlefield", ME)]);
    const next = state([card(50, "Battlefield", ME), card(51, "Battlefield", ME)]);
    const events: GameEvent[] = [{ type: "TokenCreated", data: { object_id: 51, name: "Treasure", source_id: 50 } }];
    expect(plan(prev, next, events).origins.get(51)).toEqual({ kind: "object", id: 50 });
  });

  it("fades in a card with no known origin", () => {
    const p = plan(state([]), state([card(60, "Battlefield", ME)]));
    expect(p.origins.get(60)).toEqual({ kind: "fade" });
  });
});

describe("planMotion: hidden information", () => {
  const hand = [card(10, "Hand", THEM), card(11, "Hand", THEM), card(12, "Hand", THEM)];

  function castFromTheirHand(id: number) {
    const next = hand.map((c) => (c.id === id ? card(id, "Stack", THEM) : c));
    return plan(state(hand), state(next, { stack: [spell(id)] }));
  }

  it("starts a card the opponent casts from the middle of their hand, never from its slot", () => {
    expect(castFromTheirHand(10).origins.get(10)).toEqual({ kind: "anchor", anchor: "hand:1" });
    expect(castFromTheirHand(12).origins.get(12)).toEqual({ kind: "anchor", anchor: "hand:1" });
  });

  it("plans the same motion whichever card they held longest", () => {
    const first = castFromTheirHand(10);
    const last = castFromTheirHand(12);
    expect([...first.origins.values()]).toEqual([...last.origins.values()]);
    expect([...first.destinations.values()]).toEqual([...last.destinations.values()]);
    expect(first.pileFlights).toEqual(last.pileFlights);
    expect(first.drawnBacks).toEqual(last.drawnBacks);
  });

  it("flies an opponent's discard from the middle of their hand", () => {
    const next = hand.map((c) => (c.id === 11 ? card(11, "Graveyard", THEM) : c));
    expect(plan(state(hand), state(next)).pileFlights).toEqual([{ from: "hand:1", to: "graveyard:1", ids: [11] }]);
  });

  it("keeps move times fixed by distance alone, capped at 200 ms", () => {
    expect(moveDuration(0)).toBe(160);
    expect(moveDuration(400)).toBe(160);
    expect(moveDuration(800)).toBe(176);
    expect(moveDuration(5000)).toBe(MOVE_MAX_MS);
  });

  it("keeps a group's stagger short whatever its size", () => {
    expect(staggerDelay(0, 1)).toBe(0);
    for (const count of [2, 3, 7, 40]) {
      expect(staggerDelay(count - 1, count)).toBeLessThanOrEqual(STAGGER_TOTAL_MS);
    }
  });

  it("lands every card of a staggered group within 200 ms", () => {
    for (const count of [2, 7, 40]) {
      for (let i = 0; i < count; i++) {
        const delay = staggerDelay(i, count);
        expect(delay + withinGroup(moveDuration(5000), delay)).toBeLessThanOrEqual(MOVE_MAX_MS);
        expect(withinGroup(moveDuration(5000), delay)).toBeGreaterThanOrEqual(MOVE_MAX_MS - STAGGER_TOTAL_MS);
      }
    }
    expect(withinGroup(160, 0)).toBe(160);
  });
});

describe("planMotion: marks", () => {
  it("marks permanents dealt damage, not players or zero damage", () => {
    const board = [card(70, "Battlefield", THEM), card(71, "Battlefield", THEM)];
    const events: GameEvent[] = [
      { type: "DamageDealt", data: { source_id: 1, target: { Object: 70 }, amount: 3, is_combat: true } },
      { type: "DamageDealt", data: { source_id: 1, target: { Object: 71 }, amount: 0, is_combat: true } },
      { type: "DamageDealt", data: { source_id: 1, target: { Player: THEM }, amount: 2, is_combat: true } },
    ];
    expect(plan(state(board), state(board), events).hits).toEqual([70]);
  });

  it("pulses a permanent whose power, toughness or counters changed", () => {
    const prev = state([card(80, "Battlefield", ME, { power: 2, toughness: 2 }), card(81, "Battlefield", ME)]);
    const next = state([
      card(80, "Battlefield", ME, { power: 3, toughness: 3 }),
      card(81, "Battlefield", ME, { counters: { P1P1: 1 } as GameObject["counters"] }),
    ]);
    expect(plan(prev, next).pulses.sort()).toEqual([80, 81]);
  });

  it("pulses a permanent that blinked in place", () => {
    const prev = state([card(90, "Battlefield", ME, { incarnation: 0 })]);
    const next = state([card(90, "Battlefield", ME, { incarnation: 1 })]);
    const p = plan(prev, next);
    expect(p.pulses).toEqual([90]);
    expect(p.origins.size).toBe(0);
  });

  it("reports life changes per player", () => {
    const prev = state([], { players: buildPlayers([{ id: ME, life: 20 }, { id: THEM, life: 20 }]) });
    const next = state([], { players: buildPlayers([{ id: ME, life: 18 }, { id: THEM, life: 23 }]) });
    const p = plan(prev, next);
    expect(p.life.get(ME)).toBe(-2);
    expect(p.life.get(THEM)).toBe(3);
  });

  it("marks the source of an ability that just went on the stack, not of spells", () => {
    const board = [card(100, "Battlefield", ME), card(101, "Stack", THEM)];
    const prev = state(board);
    const next = state(board, { stack: [spell(101), ability(102, 100)] });
    expect(plan(prev, next).sources).toEqual([100]);
    // Already on the stack last update: no new mark.
    expect(plan(next, next).sources).toEqual([]);
  });
});
