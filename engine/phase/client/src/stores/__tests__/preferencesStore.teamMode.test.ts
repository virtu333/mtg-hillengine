import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../config/teamMode.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../config/teamMode.ts")>()),
  isTeamMode: () => true,
}));

const PREFS = "phase-preferences";
const SWITCHED = "phase-team-instant-animations";
const MANUAL_PAYMENT = "phase-team-manual-payment";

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
    localStorage.removeItem(MANUAL_PAYMENT);
  });
  afterEach(() => {
    localStorage.removeItem(PREFS);
    localStorage.removeItem(SWITCHED);
    localStorage.removeItem(MANUAL_PAYMENT);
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

  // Dave, 2026-12-15: team players tap their own lands for spells.
  it("starts new players paying for spells by hand", async () => {
    const store = await loadStore();
    expect(store.getState().spellPaymentMode).toBe("manual");
  });

  it("moves a player saved with the old automatic default to paying by hand, once", async () => {
    savePrefs({ spellPaymentMode: "auto" });
    let store = await loadStore();
    expect(store.getState().spellPaymentMode).toBe("manual");

    store.getState().setSpellPaymentMode("auto");
    store = await loadStore();
    expect(store.getState().spellPaymentMode).toBe("auto");
  });

  it("keeps Ask before sacrificing", async () => {
    savePrefs({ spellPaymentMode: "autoExceptSacrificialMana" });
    const store = await loadStore();
    expect(store.getState().spellPaymentMode).toBe("autoExceptSacrificialMana");
  });
});
