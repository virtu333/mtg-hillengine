import { afterEach, describe, expect, it } from "vitest";

import { gameAddress, gameCodeOf, rememberGameAddress, rememberGameCode, seatBelongsTo } from "../gameAddress";

describe("game address", () => {
  afterEach(() => localStorage.clear());

  it("keeps how a game was opened, without a room password", () => {
    rememberGameAddress("g-1", "?mode=join&code=ABC123&password=hunter2&assist=study");
    expect(gameAddress("g-1")).toBe("/game/g-1?mode=join&code=ABC123&assist=study");
  });

  it("ties a game to the server game its seat was saved for", () => {
    // Match A was hosted here; match B, started later, holds the seat now.
    rememberGameAddress("g-a", "?mode=host");
    rememberGameCode("g-a", "aaa111");
    expect(gameCodeOf("g-a")).toBe("AAA111");
    expect(seatBelongsTo("g-a", "BBB222")).toBe(false);
    expect(seatBelongsTo("g-a", "AAA111")).toBe(true);
    // A joined game is known by its join code until its seat is saved.
    rememberGameAddress("g-j", "?mode=join&code=CCC333");
    expect(seatBelongsTo("g-j", "BBB222")).toBe(false);
    // A game this browser knows nothing about keeps the old behaviour.
    expect(seatBelongsTo("g-unknown", "BBB222")).toBe(true);
    expect(gameAddress("g-a")).toBe("/game/g-a?mode=host");
  });
});
