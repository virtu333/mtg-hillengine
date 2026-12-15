import { afterEach, describe, expect, it, vi } from "vitest";

async function registryWith(config: PhaseRuntimeConfig | undefined) {
  vi.resetModules();
  window.__PHASE_CONFIG__ = config;
  return (await import("../feedRegistry")).FEED_REGISTRY;
}

describe("FEED_REGISTRY — team decks", () => {
  afterEach(() => {
    window.__PHASE_CONFIG__ = undefined;
    vi.resetModules();
  });

  it("lists the team feed first when the deployment names one", async () => {
    const registry = await registryWith({ teamDecksUrl: "/feeds/team.json" });
    expect(registry[0]).toMatchObject({
      id: "team-decks",
      type: "bundled",
      format: "standard",
      url: "/feeds/team.json",
      mayBeEmpty: true,
    });
  });

  it("lists a team feed for each format the workspace can send players to, beside the Standard one", async () => {
    const registry = await registryWith({ teamDecksUrl: "/feeds/team.json" });
    const team = registry.filter((source) => source.id.startsWith("team-decks"));
    expect(team.map((source) => [source.id, source.format, source.url])).toEqual([
      ["team-decks", "standard", "/feeds/team.json"],
      ["team-decks-modern", "modern", "/feeds/team-modern.json"],
      ["team-decks-pioneer", "pioneer", "/feeds/team-pioneer.json"],
    ]);
    expect(team.every((source) => source.type === "bundled" && source.mayBeEmpty)).toBe(true);
  });

  it("names the other formats' feeds beside any configured address", async () => {
    const { teamFeedUrl } = await import("../feedRegistry");
    expect(teamFeedUrl("/feeds/team.json", "Standard")).toBe("/feeds/team.json");
    expect(teamFeedUrl("/feeds/team.json?v=2", "Modern")).toBe("/feeds/team-modern.json?v=2");
    expect(teamFeedUrl("https://ws.test/api/phase/feed", "Pioneer")).toBe("https://ws.test/api/phase/feed-pioneer");
  });

  it("leaves it out without config or with an unusable address", async () => {
    for (const config of [undefined, { teamDecksUrl: "//evil.example/x" }, { teamDecksUrl: "javascript:alert(1)" }]) {
      const registry = await registryWith(config);
      expect(registry.some((source) => source.id.startsWith("team-decks"))).toBe(false);
    }
  });
});
