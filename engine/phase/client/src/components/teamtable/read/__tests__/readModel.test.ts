import { describe, expect, it } from "vitest";

import type { GameObject, ObjectId } from "../../../../adapter/types.ts";
import { buildGameObject } from "../../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../../test/factories/gameStateFactory.ts";
import type { FeedDeck } from "../../../../types/feed.ts";
import {
  cardKey,
  chanceInHand,
  checkLines,
  deckRows,
  hiddenKnown,
  nextSlots,
  publicCards,
  rankDecks,
  verdictFor,
  verdictText,
  type ReadMark,
} from "../readModel.ts";

function obj(id: ObjectId, name: string, zone: GameObject["zone"], extra: Partial<GameObject> = {}): GameObject {
  return buildGameObject({ id, card_id: id, name, zone, owner: 1, controller: 1, display_visible_to_viewer: true, ...extra });
}

function deck(name: string, main: [string, number][], sideboard: [string, number][] = []): FeedDeck {
  return {
    name,
    colors: [],
    main: main.map(([n, count]) => ({ name: n, count })),
    sideboard: sideboard.map(([n, count]) => ({ name: n, count })),
  };
}

const mark = (m: ReadMark["mark"], draws = 0, seen = 0): ReadMark => ({ mark: m, turn: 1, why: "", draws, seen });

describe("read panel model", () => {
  it("compares names by front face, ignoring case", () => {
    expect(cardKey("Elusive Otter // Grove's Bounty")).toBe("elusive otter");
    expect(cardKey("Steam Vents")).toBe(cardKey("steam vents"));
  });

  it("counts their public cards and leaves out tokens, copies, face-down and hidden cards", () => {
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
      objects: {
        1: obj(1, "Steam Vents", "Battlefield"),
        2: obj(2, "Opt", "Graveyard"),
        3: obj(3, "Opt", "Graveyard"),
        4: obj(4, "Wild Ride", "Stack"),
        5: obj(5, "Soldier", "Battlefield", { is_token: true }),
        6: obj(6, "Opt", "Stack", { is_copy: true }),
        7: obj(7, "Hidden", "Exile", { face_down: true }),
        8: obj(8, "Shock", "Hand"),
        9: obj(9, "Island", "Battlefield", { owner: 0, controller: 0 }),
      },
    });
    const seen = publicCards(state, 1);
    expect([...seen.entries()]).toEqual([
      ["steam vents", { name: "Steam Vents", count: 1 }],
      ["opt", { name: "Opt", count: 2 }],
      ["wild ride", { name: "Wild Ride", count: 1 }],
    ]);
  });

  it("reads their known hand and library top from what the engine shows this seat", () => {
    const state = buildGameState({
      players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: [1, 2, 3], library: [4, 5, 6] })],
      objects: {
        1: obj(1, "Opt", "Hand"),
        2: obj(2, "Hidden", "Hand", { display_visible_to_viewer: false }),
        3: obj(3, "Opt", "Hand"),
        4: obj(4, "Slickshot Show-Off", "Library"),
        5: obj(5, "Hidden", "Library", { display_visible_to_viewer: false }),
        6: obj(6, "Hidden", "Library", { display_visible_to_viewer: false }),
      },
    });
    const known = hiddenKnown(state, 1, 0);
    expect(known.hand.get("opt")).toBe(2);
    expect(known.unknownInHand).toBe(1);
    expect(known.top).toEqual({ key: "slickshot show-off", name: "Slickshot Show-Off" });
    expect(known.library.get("slickshot show-off")).toBe(1);
    expect(known.handSize).toBe(3);
    expect(known.librarySize).toBe(3);
  });

  it("guesses the list that holds what they have shown", () => {
    const decks = [
      deck("Izzet Spellementals", [["Opt", 4], ["Steam Vents", 4]]),
      deck("Izzet Prowess", [["Elusive Otter", 4], ["Opt", 3], ["Steam Vents", 4]]),
      deck("Mono-Green Landfall", [["Forest", 20]]),
    ];
    expect(rankDecks(decks, new Map())).toEqual(["Izzet Spellementals", "Izzet Prowess", "Mono-Green Landfall"]);
    const shown = new Map([
      ["steam vents", { count: 1 }],
      ["elusive otter", { count: 1 }],
    ]);
    expect(rankDecks(decks, shown)[0]).toBe("Izzet Prowess");
  });

  it("orders rows by group, keeps the list's order, and puts unlisted cards they showed on top", () => {
    const info = new Map([
      ["elusive otter", { types: ["Creature"] }],
      ["opt", { types: ["Instant"] }],
      ["steam vents", { types: ["Land"] }],
      ["spell pierce", { types: ["Instant"] }],
    ]);
    const list = deck("Izzet Prowess", [["Steam Vents", 4], ["Opt", 3], ["Elusive Otter // Grove's Bounty", 4]], [["Spell Pierce", 2]]);
    const shown = new Map([["lightning bolt", { name: "Lightning Bolt", count: 1 }]]);
    const game1 = deckRows(list, info, 1, shown).map((r) => `${r.group}:${r.name}:${r.count}`);
    expect(game1).toEqual(["Other cards:Lightning Bolt:1", "Creatures:Elusive Otter:4", "Spells:Opt:3", "Lands:Steam Vents:4"]);
    const game2 = deckRows(list, info, 2, new Map()).map((r) => `${r.group}:${r.name}`);
    expect(game2[0]).toBe("Sideboard:Spell Pierce");
  });

  it("works out the count-only chance they hold a card", () => {
    // 4 copies, 40 unknown cards, 6 in hand: 1 - C(36,6)/C(40,6).
    expect(chanceInHand(4, 40, 6)).toBeCloseTo(0.4925, 3);
    expect(chanceInHand(0, 40, 6)).toBe(0);
    expect(chanceInHand(4, 40, 0)).toBe(0);
    expect(chanceInHand(4, 4, 6)).toBe(1);
  });

  it("checks marks against their seen hand", () => {
    expect(verdictFor(mark("out"), false, 0, 3)).toBe("right");
    expect(verdictFor(mark("out"), true, 0, 0)).toBe("had");
    expect(verdictFor(mark("out", 1), true, 0, 2)).toBe("has_now");
    expect(verdictFor(mark("down"), false, 0, 0)).toBe("right");
    expect(verdictFor(mark("up"), true, 0, 0)).toBe("called");
    // They cast it after the mark: the read was right even though it's gone.
    expect(verdictFor(mark("up", 0, 0), false, 1, 0)).toBe("called");
    expect(verdictFor(mark("up"), false, 0, 0)).toBe("missed");

    const lines = checkLines(
      { "spirebluff canal": { ...mark("out", 2), name: "Spirebluff Canal" } },
      new Map([["spirebluff canal", 1]]),
      new Map(),
      3,
    );
    expect(lines).toEqual([{ name: "Spirebluff Canal", verdict: "has_now", since: 1 }]);
    expect(verdictText(lines[0])).toBe("Has it now, 1 draw since your mark");
  });

  it("stamps cards that arrive after their hand was fully seen", () => {
    expect(nextSlots(null, 0, 1, 5)).toBeNull();
    expect(nextSlots([], 0, 1, 5)).toEqual([5]);
    expect(nextSlots([5], 1, 2, 6)).toEqual([5, 6]);
    expect(nextSlots([5, 6], 2, 1, 6)).toEqual([6]);
    expect(nextSlots([6], 1, 0, 7)).toEqual([]);
  });
});
