import { describe, expect, it } from "vitest";

import type { GameEvent } from "../../../../adapter/types.ts";
import { pickCue } from "../sounds.ts";

const land: GameEvent = { type: "LandPlayed", data: { object_id: 1, player_id: 0, from_zone: "Hand" } };
const cast: GameEvent = { type: "SpellCast", data: { card_id: 2, controller: 1, object_id: 2 } };
const died: GameEvent = { type: "CreatureDestroyed", data: { object_id: 3, source_id: null } };
const hit: GameEvent = { type: "DamageDealt", data: { source_id: 4, target: { Player: 1 }, amount: 3, is_combat: true } };
const gain: GameEvent = { type: "LifeChanged", data: { player_id: 0, amount: 2 } };

describe("pickCue", () => {
  it("plays nothing for updates without a public table event", () => {
    expect(pickCue([])).toBeNull();
    expect(pickCue([gain])).toBeNull();
  });

  it("plays one cue per update, the most important", () => {
    expect(pickCue([land])).toBe("place");
    expect(pickCue([land, cast])).toBe("cast");
    expect(pickCue([cast, died])).toBe("gone");
    expect(pickCue([died, hit, cast])).toBe("hit");
  });
});
