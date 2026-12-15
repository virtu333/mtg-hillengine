import { describe, expect, it } from "vitest";

import type { GameEvent, GameObject, ObjectId } from "../../../../adapter/types.ts";
import { buildGameObject } from "../../../../test/factories/gameObjectFactory.ts";
import { buildGameState, buildPlayer } from "../../../../test/factories/gameStateFactory.ts";
import type { FeedDeck } from "../../../../types/feed.ts";
import {
  cardKey,
  chanceInHand,
  checkLines,
  deckRows,
  handMoves,
  hiddenKnown,
  listedName,
  listKeys,
  nextSlots,
  oddsLines,
  publicCards,
  rankDecks,
  verdictFor,
  verdictText,
  type DeckRow,
  type HiddenKnown,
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

const mark = (m: ReadMark["mark"], draws = 0, extra: Partial<ReadMark> = {}): ReadMark => ({ mark: m, turn: 1, why: "", draws, ...extra });

const drew = (player: number): GameEvent => ({ type: "CardDrawn", data: { player_id: player, object_id: 0, nth_in_turn: 1, nth_in_step: 1 } });
const moved = (id: ObjectId, from: GameObject["zone"], to: GameObject["zone"]): GameEvent => ({ type: "ZoneChanged", data: { object_id: id, from, to } });

function known(over: Partial<HiddenKnown>): HiddenKnown {
  return { hand: new Map(), library: new Map(), top: null, handSize: 2, librarySize: 50, unknownInHand: 2, ...over };
}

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
    expect(verdictFor(mark("out"), false, 3)).toBe("right");
    expect(verdictFor(mark("out"), true, 0)).toBe("had");
    expect(verdictFor(mark("out", 1), true, 2)).toBe("has_now");
    expect(verdictFor(mark("down"), false, 0)).toBe("right");
    expect(verdictFor(mark("up"), true, 0)).toBe("called");
    expect(verdictFor(mark("up", 1), true, 3)).toBe("has_now");
    expect(verdictFor(mark("up"), false, 0)).toBe("missed");

    const lines = checkLines(
      { "spirebluff canal": { ...mark("out", 2), name: "Spirebluff Canal" } },
      new Map([["spirebluff canal", 1]]),
      3,
    );
    expect(lines).toEqual([{ name: "Spirebluff Canal", verdict: "has_now", since: 1 }]);
    expect(verdictText(lines[0])).toBe("Has it now, 1 draw since your mark");
  });

  it("grades a card that left their hand after the mark by when it left", () => {
    // Ruled out, then played before their next draw: they had it all along.
    expect(verdictFor(mark("out", 2, { left: 2 }), false, 4)).toBe("had");
    // Played after a draw: it may have been that draw.
    const later = checkLines({ "spirebluff canal": { ...mark("out", 2, { left: 3 }), name: "Spirebluff Canal" } }, new Map(), 4);
    expect(later).toEqual([{ name: "Spirebluff Canal", verdict: "had_later", since: 1 }]);
    expect(verdictText(later[0])).toBe("Had it 1 draw after your mark");
    // A likely card they cast before drawing again was called.
    expect(verdictFor(mark("up", 0, { left: 0 }), false, 2)).toBe("called");
    expect(verdictFor(mark("up", 0, { left: 1 }), false, 2)).toBe("had_later");
    // A card left their hand unseen: a card that never showed can't be graded.
    expect(verdictFor(mark("out", 0, { unseen: true }), false, 1)).toBe("unclear");
    expect(verdictFor(mark("up", 0, { unseen: true }), false, 1)).toBe("unclear");
    expect(verdictText({ name: "Opt", verdict: "unclear", since: 0 })).toBe("Can't tell: a card left their hand unseen");
  });

  it("follows their hand through an update: draws, cards leaving in view, cards leaving unseen", () => {
    const after = (hand: number[], objects: Record<number, GameObject>) =>
      buildGameState({ players: [buildPlayer({ id: 0, hand: [90] }), buildPlayer({ id: 1, hand })], objects: { 90: obj(90, "Mine", "Hand", { owner: 0 }), ...objects } });
    // Drew, then played Spirebluff Canal: 3 cards before, 3 after.
    const played = after([1, 2, 3], { 50: obj(50, "Spirebluff Canal", "Battlefield") });
    expect(handMoves([drew(1), moved(50, "Hand", "Battlefield")], played, 1, 3)).toEqual({
      draws: 1,
      left: [{ keys: ["spirebluff canal"], after: 1 }],
      unseenLeft: 0,
    });
    // Played before drawing, in one update.
    expect(handMoves([moved(50, "Hand", "Battlefield"), drew(1)], played, 1, 3).left).toEqual([{ keys: ["spirebluff canal"], after: 0 }]);
    // My own card leaving my hand, or a draw of mine, is not theirs.
    expect(handMoves([drew(0), moved(90, "Hand", "Battlefield")], after([1, 2, 3], {}), 1, 3)).toEqual({ draws: 0, left: [], unseenLeft: 0 });
    // Hand shrank with nothing in view: a card left unseen (put back, say).
    expect(handMoves([], after([1, 2], {}), 1, 3)).toEqual({ draws: 0, left: [], unseenLeft: 1 });
    // Hand grew by more than the draws: the extra card counts as a draw, before the play.
    expect(handMoves([moved(50, "Hand", "Battlefield"), drew(1)], after([1, 2, 3, 4], { 50: obj(50, "Spirebluff Canal", "Battlefield") }), 1, 3)).toEqual({
      draws: 2,
      left: [{ keys: ["spirebluff canal"], after: 1 }],
      unseenLeft: 0,
    });
    // A card returned to their hand in view is not a draw.
    expect(handMoves([moved(60, "Battlefield", "Hand")], after([1, 2, 60], { 60: obj(60, "Elusive Otter", "Hand") }), 1, 2)).toEqual({ draws: 0, left: [], unseenLeft: 0 });
    // A face-down card leaving is not seen; with no size to compare, nothing is guessed.
    expect(handMoves([moved(70, "Hand", "Exile")], after([1], { 70: obj(70, "Secret", "Exile", { face_down: true }) }), 1, null)).toEqual({ draws: 0, left: [], unseenLeft: 0 });
  });

  it("matches a card shown as its other face to the name the lists use", () => {
    // Cast as its Adventure: the spell shows, the creature waits in back_face.
    const bounty = obj(80, "Grove's Bounty", "Stack", {
      back_face: { name: "Elusive Otter", power: 1, toughness: 1, card_types: { supertypes: [], core_types: ["Creature"], subtypes: [] }, mana_cost: { type: "NoCost" }, keywords: [], abilities: [], color: [] },
    } as Partial<GameObject>);
    const state = buildGameState({ players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1, hand: [1] })], objects: { 80: bounty } });
    expect(handMoves([moved(80, "Hand", "Stack")], state, 1, 2).left).toEqual([{ keys: ["grove's bounty", "elusive otter"], after: 0 }]);
    const listed = listKeys([deck("Izzet Prowess", [["Elusive Otter // Grove's Bounty", 4]])]);
    expect(listedName(bounty, listed)).toEqual({ key: "elusive otter", name: "Elusive Otter" });
    expect([...publicCards(state, 1, listed).keys()]).toEqual(["elusive otter"]);
    // With no list holding either name, the face shown.
    expect(listedName(bounty, new Set())).toEqual({ key: "grove's bounty", name: "Grove's Bounty" });
  });

  it("says a known copy is known and gives the odds of another", () => {
    const opt: DeckRow = { key: "opt", name: "Opt", count: 4, group: "Spells" };
    // One Opt known, one unknown card: they hold one for sure; the question is a second.
    const lines = oddsLines(opt, 0, known({ hand: new Map([["opt", 1]]), unknownInHand: 1 }), 40);
    expect(lines[0]).toBe("One is in their hand. You've seen it.");
    expect(lines[1]).toBe("By count alone, 7% they hold another.");
    expect(lines[2]).toBe("3 of 4 not seen yet.");
    // Whole hand known.
    expect(oddsLines(opt, 0, known({ hand: new Map([["opt", 2]]), unknownInHand: 0 }), 40)).toEqual(["2 are in their hand. You've seen them."]);
    expect(oddsLines(opt, 0, known({ unknownInHand: 0 }), 40)).toEqual(["Not in their hand: every card there is known."]);
    // Every other copy seen elsewhere.
    expect(oddsLines(opt, 3, known({ hand: new Map([["opt", 1]]), unknownInHand: 1 }), 40)).toEqual([
      "One is in their hand. You've seen it.",
      "Every other copy is accounted for.",
    ]);
    // Nothing known: the plain chance.
    expect(oddsLines(opt, 0, known({}), 40)[0]).toBe("By count alone, 19% they hold one.");
  });

  it("stamps cards that arrive after their hand was fully seen", () => {
    expect(nextSlots(null, 0, 1, 5)).toBeNull();
    expect(nextSlots([], 0, 1, 5)).toEqual([5]);
    expect(nextSlots([5], 1, 2, 6)).toEqual([5, 6]);
    expect(nextSlots([5, 6], 2, 1, 6)).toEqual([6]);
    expect(nextSlots([6], 1, 0, 7)).toEqual([]);
  });
});
