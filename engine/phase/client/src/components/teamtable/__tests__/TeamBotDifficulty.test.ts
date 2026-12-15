import { describe, expect, it } from "vitest";

import { teamBotDifficulty } from "../TeamStart.tsx";

describe("teamBotDifficulty", () => {
  it("reads hands at standard strength by default", () => {
    expect(teamBotDifficulty(null)).toBe("Medium+read=standard");
    expect(teamBotDifficulty("nonsense")).toBe("Medium+read=standard");
  });

  it("takes the workspace's strength", () => {
    expect(teamBotDifficulty("counts")).toBe("Medium+read=counts");
    expect(teamBotDifficulty("Full")).toBe("Medium+read=full");
  });

  it("keeps upstream's all-seeing bot only when asked for", () => {
    expect(teamBotDifficulty("perfect")).toBe("Medium");
  });

  it("survives the game URL", () => {
    const url = new URL(`https://x/game/1?difficulty=${encodeURIComponent(teamBotDifficulty(null))}`);
    expect(url.searchParams.get("difficulty")).toBe("Medium+read=standard");
  });
});
