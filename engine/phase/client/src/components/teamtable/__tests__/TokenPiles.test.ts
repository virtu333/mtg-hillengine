import { describe, expect, it } from "vitest";

import type { GameObject, ObjectId } from "../../../adapter/types.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import {
  countersKey,
  type GhostMemory,
  isPiledToken,
  openPilesWhereIdentityMatters,
  placeGhostSlots,
  tokenPiles,
} from "../Battlefield.tsx";

const map = (id: ObjectId, extra: Partial<GameObject> = {}) =>
  buildGameObject({
    id,
    name: "Map",
    zone: "Battlefield",
    is_token: true,
    token_image_ref: { scryfall_id: "s", preset_id: "map" },
    card_types: { supertypes: [], core_types: ["Artifact"], subtypes: ["Map"] },
    ...extra,
  } as Partial<GameObject>) as GameObject;

const pile = (members: GameObject[]) => ({ kind: "card" as const, obj: members[0], count: members.length, memberIds: members.map((m) => m.id) });
const objectsOf = (members: GameObject[]) => Object.fromEntries(members.map((m) => [String(m.id), m]));

describe("team table: resource token piles", () => {
  it("piles noncreature tokens, not creature tokens or attached ones", () => {
    expect(isPiledToken(map(1))).toBe(true);
    expect(isPiledToken(map(2, { card_types: { supertypes: [], core_types: ["Artifact", "Creature"], subtypes: ["Thopter"] } }))).toBe(false);
    expect(isPiledToken(map(3, { attached_to: { type: "Object", data: 9 } }))).toBe(false);
    expect(isPiledToken(map(4, { is_token: false }))).toBe(false);
  });

  it("piles only predefined tokens: a token copy of a card stays with the permanents", () => {
    const ring = map(5, { name: "The One Ring", token_image_ref: null, card_types: { supertypes: ["Legendary"], core_types: ["Artifact"], subtypes: [] } });
    expect(isPiledToken(ring)).toBe(false);
  });

  it("does not pile a token with something attached to it", () => {
    expect(isPiledToken(map(6, { attachments: [40] }))).toBe(false);
  });

  it("stacks identical tokens whatever their printing, and splits tapped from untapped", () => {
    const tokens = [
      map(1, { token_image_ref: { preset_id: "lci-map" } } as Partial<GameObject>),
      map(2, { token_image_ref: { preset_id: "plst-map" } } as Partial<GameObject>),
      map(3),
      map(4, { tapped: true }),
    ];
    const piles = tokenPiles(tokens, () => "");
    expect(piles.map((p) => p.memberIds)).toEqual([[1, 2, 3], [4]]);
  });

  it("splits tokens that carry different counters, read from the counters the card draws", () => {
    const piles = tokenPiles([map(1), map(2, { counters: { charge: 1 } } as Partial<GameObject>)], () => "");
    expect(piles).toHaveLength(2);
    expect(countersKey(map(3, { counters: { charge: 0 } } as Partial<GameObject>))).toBe("");
  });
});

describe("team table: piles open where a card's identity matters", () => {
  const treasures = [1, 2, 3].map((id) => map(id, { name: "Treasure" }));

  it("keeps a pile closed when nothing singles out a member", () => {
    const slots = openPilesWhereIdentityMatters([pile(treasures)], new Set(), objectsOf(treasures));
    expect(slots.map((s) => s.memberIds)).toEqual([[1, 2, 3]]);
  });

  it("opens the pile when a spell on the stack targets the second Treasure", () => {
    // Abrade on Treasure 2: a click on the pile must not sacrifice Treasure 1.
    const slots = openPilesWhereIdentityMatters([pile(treasures)], new Set([2]), objectsOf(treasures));
    expect(slots.map((s) => s.memberIds)).toEqual([[1], [2], [3]]);
  });

  it("opens the pile when a prompt asks for two of three, so each can be picked", () => {
    const slots = openPilesWhereIdentityMatters([pile(treasures)], new Set([1, 2, 3]), objectsOf(treasures));
    expect(slots).toHaveLength(3);
    expect(slots.every((s) => s.count === 1)).toBe(true);
  });

  it("opens a pile when one member has something attached, so the attachment shows", () => {
    const enchanted = [map(1), map(2, { attachments: [50] })];
    const slots = openPilesWhereIdentityMatters([pile(enchanted)], new Set(), objectsOf(enchanted));
    expect(slots.map((s) => s.memberIds)).toEqual([[1], [2]]);
  });
});

describe("team table: no outline for a token that left", () => {
  it("leaves no ghost slot when a token is sacrificed", () => {
    const bear = buildGameObject({ id: 10, name: "Bear", zone: "Battlefield" }) as GameObject;
    const thopter = map(11, { name: "Thopter", card_types: { supertypes: [], core_types: ["Artifact", "Creature"], subtypes: ["Thopter"] } });
    const memory: GhostMemory = { turnKey: "1:3", order: [], seen: new Map() };
    placeGhostSlots(memory, [bear, thopter], new Set([10, 11]), "1:3");
    const slots = placeGhostSlots(memory, [], new Set(), "1:3");
    expect(slots.map((s) => `${s.kind}:${s.obj.id}`)).toEqual(["ghost:10"]);
  });

  it("leaves no outline from the last game when the next game starts", () => {
    const bear = buildGameObject({ id: 10, name: "Bear", zone: "Battlefield" }) as GameObject;
    const memory: GhostMemory = { gameKey: "g:1", turnKey: "g:1:7", order: [], seen: new Map() };
    placeGhostSlots(memory, [bear], new Set([10]), "g:1:7", "g:1");
    // Game 2, turn 1: the board is empty and nothing from game 1 lingers.
    const slots = placeGhostSlots(memory, [], new Set(), "g:2:1", "g:2");
    expect(slots).toEqual([]);
  });
});
