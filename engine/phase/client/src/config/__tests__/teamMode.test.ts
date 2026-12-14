import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { ACTIVE_DECK_KEY } from "../../constants/storage";
import { navItemsFor } from "../../components/chrome/navItems";
import { applyDeckQueryParam, isTeamMode } from "../teamMode";

function setConfig(config: unknown) {
  if (config === undefined) delete (window as { __PHASE_CONFIG__?: unknown }).__PHASE_CONFIG__;
  else (window as { __PHASE_CONFIG__?: unknown }).__PHASE_CONFIG__ = config;
}

beforeEach(() => {
  localStorage.removeItem(ACTIVE_DECK_KEY);
  window.history.replaceState(null, "", "/");
});

afterEach(() => setConfig(undefined));

describe("team mode switch", () => {
  it("is off without a runtime config, with an empty one, and for other values", () => {
    setConfig(undefined);
    expect(isTeamMode()).toBe(false);
    setConfig({});
    expect(isTeamMode()).toBe(false);
    setConfig({ teamMode: "0" });
    expect(isTeamMode()).toBe(false);
    setConfig({ teamMode: true });
    expect(isTeamMode()).toBe(false);
  });

  it("is on for teamMode \"1\" or \"true\"", () => {
    setConfig({ teamMode: "1" });
    expect(isTeamMode()).toBe(true);
    setConfig({ teamMode: "true" });
    expect(isTeamMode()).toBe(true);
  });

  it("drops the draft entry from the navigation only in team mode", () => {
    setConfig(undefined);
    expect(navItemsFor(false).map((item) => item.key)).toContain("draft");
    setConfig({ teamMode: "1" });
    expect(navItemsFor(true).map((item) => item.key)).toEqual(["home", "play", "online", "decks"]);
  });
});

describe("?deck= on arrival", () => {
  it("makes the named deck active and clears the parameter in team mode", () => {
    setConfig({ teamMode: "1" });
    window.history.replaceState(null, "", "/setup?deck=Dimir%20Midrange%20(team)&format=Standard#x");
    applyDeckQueryParam();
    expect(localStorage.getItem(ACTIVE_DECK_KEY)).toBe("Dimir Midrange (team)");
    expect(`${window.location.pathname}${window.location.search}${window.location.hash}`).toBe("/setup?format=Standard#x");
  });

  it("leaves the deck builder's own ?deck= alone", () => {
    setConfig({ teamMode: "1" });
    window.history.replaceState(null, "", "/deck-builder?deck=Mine&returnTo=%2Fsetup");
    applyDeckQueryParam();
    expect(localStorage.getItem(ACTIVE_DECK_KEY)).toBeNull();
    expect(window.location.search).toBe("?deck=Mine&returnTo=%2Fsetup");
  });

  it("does nothing outside team mode or without a deck", () => {
    setConfig(undefined);
    window.history.replaceState(null, "", "/setup?deck=Anything");
    applyDeckQueryParam();
    expect(localStorage.getItem(ACTIVE_DECK_KEY)).toBeNull();
    expect(window.location.search).toBe("?deck=Anything");

    setConfig({ teamMode: "1" });
    window.history.replaceState(null, "", "/setup?deck=%20");
    applyDeckQueryParam();
    expect(localStorage.getItem(ACTIVE_DECK_KEY)).toBeNull();
  });
});
