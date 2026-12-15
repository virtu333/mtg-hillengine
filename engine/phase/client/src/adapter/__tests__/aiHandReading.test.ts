import { describe, expect, it } from "vitest";

import { baseDifficulty, wantsClosedDecklists } from "../aiHandReading";

describe("AI label options", () => {
  it("keeps the difficulty when hand-reading options follow it", () => {
    expect(baseDifficulty("VeryHard")).toBe("VeryHard");
    expect(baseDifficulty("VeryHard+read=standard+lists=closed")).toBe("VeryHard");
    expect(baseDifficulty(" Medium +read=full")).toBe("Medium");
  });

  it("reads the closed-list option", () => {
    expect(wantsClosedDecklists("Medium+read=standard+lists=closed")).toBe(true);
    expect(wantsClosedDecklists("Medium+read=standard")).toBe(false);
  });
});
