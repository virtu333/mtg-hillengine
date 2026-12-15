import { describe, expect, it } from "vitest";

import { teamBotDifficulty } from "../TeamStart.tsx";

describe("teamBotDifficulty", () => {
  it("keeps upstream's all-seeing bot only when asked for", () => {
    expect(teamBotDifficulty("perfect")).toBe("Medium");
    expect(teamBotDifficulty("perfect", "closed", "typical")).toBe("Easy");
  });
});
