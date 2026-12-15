import { afterEach, describe, expect, it } from "vitest";

import { gameAddress, rememberGameAddress } from "../gameAddress";

describe("game address", () => {
  afterEach(() => localStorage.clear());

  it("keeps how a game was opened, without a room password", () => {
    rememberGameAddress("g-1", "?mode=join&code=ABC123&password=hunter2&assist=study");
    expect(gameAddress("g-1")).toBe("/game/g-1?mode=join&code=ABC123&assist=study");
  });
});
