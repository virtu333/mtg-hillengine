import { afterEach, describe, expect, it, vi } from "vitest";

import { useMultiplayerStore } from "../multiplayerStore";
import { usePreferencesStore } from "../preferencesStore";
import { setTeamProfileName } from "../teamIdentity";
import { loadTeamProfile } from "../teamProfile";

const json = (body: unknown) =>
  new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });

describe("loadTeamProfile", () => {
  afterEach(() => {
    setTeamProfileName(null);
    vi.useRealTimers();
  });

  it("does nothing where there is no team sign-in", async () => {
    useMultiplayerStore.getState().setDisplayName("Me");
    const fetchHtml = vi.fn(async () => new Response("<html></html>", { headers: { "content-type": "text/html" } }));
    expect(await loadTeamProfile(fetchHtml as unknown as typeof fetch)).toBe(false);
    expect(useMultiplayerStore.getState().displayName).toBe("Me");
  });

  it("takes the profile's name and stops, holds the name, and saves stop changes", async () => {
    vi.useFakeTimers();
    const stops = [{ phase: "Upkeep" as const, scope: "OpponentsTurns" as const }];
    const calls: { url: string; body?: string }[] = [];
    const fake = vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, body: init?.body as string | undefined });
      return url === "/api/auth/me" ? json({ name: "Dave", prefs: { stops } }) : json({});
    });
    expect(await loadTeamProfile(fake as unknown as typeof fetch)).toBe(true);
    expect(useMultiplayerStore.getState().displayName).toBe("Dave");
    expect(usePreferencesStore.getState().phaseStops).toEqual(stops);

    useMultiplayerStore.getState().setDisplayName("Someone else");
    expect(useMultiplayerStore.getState().displayName).toBe("Dave");

    const changed = [{ phase: "End" as const, scope: "AllTurns" as const }];
    usePreferencesStore.getState().setPhaseStops(changed);
    await vi.advanceTimersByTimeAsync(1000);
    const put = calls.find((c) => c.url === "/api/auth/me/prefs");
    expect(JSON.parse(put!.body!)).toEqual({ stops: changed });
  });
});
