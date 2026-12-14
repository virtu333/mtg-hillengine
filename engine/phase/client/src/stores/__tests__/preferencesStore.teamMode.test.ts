import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../config/teamMode.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../config/teamMode.ts")>()),
  isTeamMode: () => true,
}));

const PREFS = "phase-preferences";
const SWITCHED = "phase-team-instant-animations";

async function loadStore() {
  vi.resetModules();
  return (await import("../preferencesStore.ts")).usePreferencesStore;
}

function savePrefs(state: Record<string, unknown>): void {
  localStorage.setItem(PREFS, JSON.stringify({ version: 42, state }));
}

describe("preferences in the team build", () => {
  beforeEach(() => {
    localStorage.removeItem(PREFS);
    localStorage.removeItem(SWITCHED);
  });
  afterEach(() => {
    localStorage.removeItem(PREFS);
    localStorage.removeItem(SWITCHED);
  });

  it("starts new players with instant animations and a plain board", async () => {
    const store = await loadStore();
    expect(store.getState().animationSpeedMultiplier).toBe(0);
    expect(store.getState().boardBackground).toBe("plain_slate");
  });

  it("switches a player still on the old default speed to instant, once", async () => {
    savePrefs({ animationSpeedMultiplier: 1 });
    let store = await loadStore();
    expect(store.getState().animationSpeedMultiplier).toBe(0);

    store.getState().setAnimationSpeedMultiplier(1);
    store = await loadStore();
    expect(store.getState().animationSpeedMultiplier).toBe(1);
  });

  it("keeps a speed the player picked", async () => {
    savePrefs({ animationSpeedMultiplier: 0.5 });
    const store = await loadStore();
    expect(store.getState().animationSpeedMultiplier).toBe(0.5);
  });

  it("resets pacing to instant", async () => {
    savePrefs({ animationSpeedMultiplier: 1.5 });
    const store = await loadStore();
    store.getState().resetPacing();
    expect(store.getState().animationSpeedMultiplier).toBe(0);
  });
});
