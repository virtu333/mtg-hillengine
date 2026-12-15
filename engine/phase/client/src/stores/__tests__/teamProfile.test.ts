import { afterEach, describe, expect, it, vi } from "vitest";

import { useMultiplayerStore } from "../multiplayerStore";
import { usePreferencesStore } from "../preferencesStore";
import { setTeamProfileName, setTeamWorkspaceUrl, teamWorkspaceUrl } from "../teamIdentity";
import { fetchSpectatorTicket, loadTeamProfile } from "../teamProfile";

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

describe("workspace address", () => {
  afterEach(() => {
    setTeamProfileName(null);
    setTeamWorkspaceUrl(null);
  });

  it("keeps the profile's workspace address for leaving a game", async () => {
    const fake = vi.fn(async () => json({ name: "Dave", workspace: "https://ws.test/" }));
    expect(await loadTeamProfile(fake as unknown as typeof fetch)).toBe(true);
    expect(teamWorkspaceUrl()).toBe("https://ws.test");
  });

  it("refuses an address that isn't a web address", () => {
    setTeamWorkspaceUrl("javascript:alert(1)");
    expect(teamWorkspaceUrl()).toBeNull();
  });
});

describe("fetchSpectatorTicket", () => {
  it("asks the team site for a ticket to watch the named game", async () => {
    const urls: string[] = [];
    const fake = vi.fn(async (url: string) => {
      urls.push(url);
      return json({ ticket: "v1.1800000000000.ab.Dana" });
    });
    expect(await fetchSpectatorTicket("AB C1", fake as unknown as typeof fetch)).toBe("v1.1800000000000.ab.Dana");
    expect(urls).toEqual(["/api/auth/spectate-ticket?game=AB%20C1"]);
  });

  it("has none to give when not signed in, off the team site, or on a network error", async () => {
    const answers: Array<() => Promise<Response>> = [
      async () => new Response(JSON.stringify({ error: "not signed in" }), {
        status: 401,
        headers: { "content-type": "application/json" },
      }),
      async () => new Response("<html></html>", { headers: { "content-type": "text/html" } }),
      async () => json({}),
      async () => json({ ticket: 7 }),
      async () => { throw new TypeError("offline"); },
    ];
    for (const answer of answers) {
      expect(await fetchSpectatorTicket("GAME01", vi.fn(answer) as unknown as typeof fetch)).toBeNull();
    }
  });
});
