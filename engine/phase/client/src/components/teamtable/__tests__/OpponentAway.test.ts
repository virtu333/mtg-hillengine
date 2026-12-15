import { describe, expect, it } from "vitest";

import { waitWording } from "../OpponentAway";

describe("waitWording", () => {
  it("says how long the game waits in plain words", () => {
    expect(waitWording(24 * 3600)).toBe("a day");
    expect(waitWording(6 * 3600)).toBe("6 hours");
    expect(waitWording(100 * 60)).toBe("an hour or so");
    expect(waitWording(120)).toBe("2 minutes");
    expect(waitWording(40)).toBe("a minute");
    expect(waitWording(null)).toBe("a while");
  });
});
