import { describe, expect, it } from "vitest";

import { teamBotDifficulty } from "../TeamStart.tsx";

describe("teamBotDifficulty", () => {
  it("plays the strongest legal bot by default", () => {
    expect(teamBotDifficulty(null)).toBe("VeryHard+read=standard");
    expect(teamBotDifficulty("nonsense")).toBe("VeryHard+read=standard");
  });

  it("plays like a typical player when asked", () => {
    expect(teamBotDifficulty(null, null, "typical")).toBe("Medium+read=standard");
    expect(teamBotDifficulty(null, null, "strongest")).toBe("VeryHard+read=standard");
  });

  it("takes a reading strength override", () => {
    expect(teamBotDifficulty("counts")).toBe("VeryHard+read=counts");
    expect(teamBotDifficulty("Full", null, "typical")).toBe("Medium+read=full");
  });

  it("keeps upstream's all-seeing bot only when asked for", () => {
    expect(teamBotDifficulty("perfect")).toBe("VeryHard");
    expect(teamBotDifficulty("perfect", "closed", "typical")).toBe("Medium");
  });

  it("keeps your list from the bot when asked", () => {
    expect(teamBotDifficulty(null, "closed")).toBe("VeryHard+read=standard+lists=closed");
    expect(teamBotDifficulty("full", "open")).toBe("VeryHard+read=full");
  });

  it("survives the game URL", () => {
    const url = new URL(`https://x/game/1?difficulty=${encodeURIComponent(teamBotDifficulty(null))}`);
    expect(url.searchParams.get("difficulty")).toBe("VeryHard+read=standard");
  });
});
