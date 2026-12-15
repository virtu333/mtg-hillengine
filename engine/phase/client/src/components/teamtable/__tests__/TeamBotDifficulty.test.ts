import { describe, expect, it } from "vitest";

import { teamBotDifficulty } from "../TeamStart.tsx";

describe("teamBotDifficulty", () => {
  it("plays the strongest legal bot by default", () => {
    expect(teamBotDifficulty(null)).toBe("Medium+read=standard");
    expect(teamBotDifficulty("nonsense")).toBe("Medium+read=standard");
  });

  it("plays like a typical player when asked", () => {
    expect(teamBotDifficulty(null, null, "typical")).toBe("Easy+read=standard");
    expect(teamBotDifficulty(null, null, "strongest")).toBe("Medium+read=standard");
  });

  it("takes a reading strength override", () => {
    expect(teamBotDifficulty("counts")).toBe("Medium+read=counts");
    expect(teamBotDifficulty("Full", null, "typical")).toBe("Easy+read=full");
  });

  it("keeps upstream's all-seeing bot only when asked for", () => {
    expect(teamBotDifficulty("perfect")).toBe("Medium");
    expect(teamBotDifficulty("perfect", "closed", "typical")).toBe("Easy");
  });

  it("keeps your list from the bot when asked", () => {
    expect(teamBotDifficulty(null, "closed")).toBe("Medium+read=standard+lists=closed");
    expect(teamBotDifficulty("full", "open")).toBe("Medium+read=full");
  });

  it("survives the game URL", () => {
    const url = new URL(`https://x/game/1?difficulty=${encodeURIComponent(teamBotDifficulty(null))}`);
    expect(url.searchParams.get("difficulty")).toBe("Medium+read=standard");
  });
});
