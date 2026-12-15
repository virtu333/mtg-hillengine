import { describe, expect, it } from "vitest";

import type { GameObject, ObjectId } from "../../../adapter/types.ts";
import { buildGameObject } from "../../../test/factories/gameObjectFactory.ts";
import { type GhostMemory, isPiledToken, placeGhostSlots, tokenPiles } from "../Battlefield.tsx";

const map = (id: ObjectId, extra: Partial<GameObject> = {}) =>
  buildGameObject({
    id,
    name: "Map",
    zone: "Battlefield",
    is_token: true,
    card_types: { supertypes: [], core_types: ["Artifact"], subtypes: ["Map"] },
    ...extra,
  }) as GameObject;

describe("team table: resource token piles", () => {
  it("piles noncreature tokens, not creature tokens or attached ones", () => {
    expect(isPiledToken(map(1))).toBe(true);
    expect(isPiledToken(map(2, { card_types: { supertypes: [], core_types: ["Artifact", "Creature"], subtypes: ["Thopter"] } }))).toBe(false);
    expect(isPiledToken(map(3, { attached_to: { type: "Object", data: 9 } }))).toBe(false);
    expect(isPiledToken(map(4, { is_token: false }))).toBe(false);
  });

  it("stacks identical tokens whatever their printing, and splits tapped from untapped", () => {
    const tokens = [
      map(1, { token_image_ref: { preset_id: "lci-map" } } as Partial<GameObject>),
      map(2, { token_image_ref: { preset_id: "plst-map" } } as Partial<GameObject>),
      map(3),
      map(4, { tapped: true }),
    ];
    const piles = tokenPiles(tokens, () => "", () => "");
    expect(piles.map((p) => p.memberIds)).toEqual([[1, 2, 3], [4]]);
  });

  it("splits tokens that show different counters", () => {
    const piles = tokenPiles([map(1), map(2)], (id) => (id === 2 ? "Charge:1" : ""), () => "");
    expect(piles).toHaveLength(2);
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
});
