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

  it("leaves it out without config or with an unusable address", async () => {
    for (const config of [undefined, { teamDecksUrl: "//evil.example/x" }, { teamDecksUrl: "javascript:alert(1)" }]) {
      const registry = await registryWith(config);
      expect(registry.some((source) => source.id === "team-decks")).toBe(false);
    }
  });
});
