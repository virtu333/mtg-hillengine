import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { LobbyGame } from "../../../adapter/types.ts";
import { ACTIVE_DECK_KEY, saveDeckOrigins } from "../../../constants/storage.ts";
import { loadActiveGame } from "../../../stores/gameStore.ts";
import { useMultiplayerStore, type LobbySource } from "../../../stores/multiplayerStore.ts";
import { joinable, TeamStart } from "../TeamStart.tsx";

vi.mock("../../../constants/storage.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../constants/storage.ts")>()),
  loadSavedDeck: (name: string) => (name === "Dimir Control (team)" ? { main_deck: [], sideboard: [] } : null),
}));

// The team feed as last fetched (the real cache lives in IndexedDB).
let cachedTeamFeed: unknown = null;
vi.mock("../../../services/feedPersistence.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/feedPersistence.ts")>()),
  getCachedFeed: (id: string) => (id === "team-decks" ? cachedTeamFeed : null),
}));

vi.mock("../../../services/deckSubmission.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/deckSubmission.ts")>()),
  submitParsedDeck: async () => ({ main_deck: [], sideboard: [] }),
}));

const source = { url: "wss://team.test/ws" } as LobbySource;

function game(over: Partial<LobbyGame> = {}): LobbyGame {
  return { game_code: "ABC123", host_name: "Ana", created_at: Date.now() / 1000, has_password: false, format: "Standard", current_players: 1, max_players: 2, ...over };
}

function Where() {
  const loc = useLocation();
  return <div data-testid="where">{`${loc.pathname}${loc.search}`}</div>;
}

function show(query: string) {
  return render(
    <MemoryRouter initialEntries={[`/start?${query}`]}>
      <Routes>
        <Route path="/start" element={<TeamStart />} />
        <Route path="*" element={<Where />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe("team start page", () => {
  let listing: ((games: LobbyGame[], source: LobbySource) => void) | null = null;
  const startHosting = vi.fn();

  beforeEach(() => {
    localStorage.setItem(ACTIVE_DECK_KEY, "Dimir Control (team)");
    listing = null;
    startHosting.mockClear();
    useMultiplayerStore.setState({
      displayName: "Sam",
      hostingStatus: "idle",
      hostGameCode: null,
      subscribeLobby: async (onUpdate) => {
        listing = onUpdate;
        return () => {};
      },
      startHosting,
    });
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("only offers a teammate's open Standard server game", () => {
    expect(joinable(game(), "Sam")).toBe(true);
    expect(joinable(game({ host_name: "Sam" }), "Sam")).toBe(false);
    expect(joinable(game({ current_players: 2 }), "Sam")).toBe(false);
    expect(joinable(game({ is_p2p: true }), "Sam")).toBe(false);
    expect(joinable(game({ format: "Commander" }), "Sam")).toBe(false);
  });

  it("goes straight into a game against the bot", async () => {
    show("vs=goldfish&match=bo1");
    const where = await screen.findByTestId("where");
    expect(where.textContent).toMatch(/^\/game\/[0-9a-f-]+\?mode=ai&difficulty=Goldfish&format=Standard&players=2&match=bo1$/);
  });

  describe("the list the workspace picked", () => {
    const feed = (versionId: string) => ({
      id: "team-decks",
      name: "Team Decks",
      version: 1,
      updated: "2026-12-15T00:00:00Z",
      decks: [{ name: "Dimir Control (team)", colors: ["U", "B"], main: [], sideboard: [], versionId }],
    });
    beforeEach(() => {
      vi.useFakeTimers();
      saveDeckOrigins({ "Dimir Control (team)": "team-decks" });
      cachedTeamFeed = feed("v1");
    });
    afterEach(() => {
      saveDeckOrigins({});
      cachedTeamFeed = null;
    });

    it("waits for the picked version instead of launching an older list with the same name", async () => {
      show("vs=goldfish&match=bo1&version=v2");
      expect(screen.getByText("Getting your deck…")).toBeInTheDocument();
      cachedTeamFeed = feed("v2");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(screen.getByTestId("where").textContent).toMatch(/^\/game\//);
    });

    it("says the list is older than the pick when the feed never brings it", async () => {
      show("vs=goldfish&match=bo1&version=v2");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(31_000);
      });
      expect(screen.getByText(/older list of Dimir Control \(team\)/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });

    it("says when the player's own deck has the name, since a reload can't bring the list", async () => {
      saveDeckOrigins({});
      show("vs=goldfish&match=bo1&version=v1");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(31_000);
      });
      expect(screen.getByText(/You have another deck named Dimir Control \(team\)/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });
  });

  it("deals the bot the deck picked in the workspace, or a random one", async () => {
    show("vs=bot&match=bo1&bot=Dimir+Control+%28team%29");
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("saved:Dimir Control (team)");
    cleanup();
    vi.useFakeTimers();
    show("vs=bot&match=bo1&bot=Izzet+%28team%29");
    // Not in this browser's team decks yet: it waits for the feed, then plays the feed entry.
    expect(screen.getByText("Getting the bot's deck…")).toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(10_500);
    });
    vi.useRealTimers();
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("feed:team-decks:Izzet (team)");
    cleanup();
    show("vs=bot&match=bo1");
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBeNull();
  });

  it("joins a teammate who is waiting", async () => {
    show("vs=teammate&match=bo3");
    await act(async () => {});
    act(() => listing?.([game()], source));
    expect(screen.getByText("Ana is waiting")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Join" }));
    const where = await screen.findByTestId("where");
    expect(where.textContent).toContain("mode=join");
    expect(where.textContent).toContain("code=ABC123");
    expect(startHosting).not.toHaveBeenCalled();
  });

  describe("workspace lobby", () => {
    const cancelHosting = vi.fn();
    let answers: Record<string, unknown>[] = [];
    const calls: { url: string; body: Record<string, unknown> }[] = [];

    beforeEach(() => {
      cancelHosting.mockClear();
      calls.length = 0;
      answers = [];
      useMultiplayerStore.setState({
        hostingServer: "wss://team.test/ws",
        playerSlots: [],
        pendingGameRoute: null,
        cancelHosting: () => {
          cancelHosting();
          useMultiplayerStore.setState({ hostingStatus: "idle" });
        },
        ensureSubscriptionSocket: async () => ({ serverInfo: { mode: "Full" } }) as never,
      });
      vi.stubGlobal("fetch", vi.fn(async (url: string, init: RequestInit) => {
        calls.push({ url, body: JSON.parse(String(init.body)) });
        return new Response(JSON.stringify(answers.shift() ?? { status: "open" }), { status: 200 });
      }));
    });

    it("opens the listed game under its code, privately, with the host's settings", async () => {
      show("vs=teammate&match=bo1&assist=rehearsal&lobby=L1&code=QWE123");
      await act(async () => {});
      expect(startHosting).toHaveBeenCalledTimes(1);
      const [settings, , server] = startHosting.mock.calls[0];
      expect(settings).toMatchObject({ requestedCode: "QWE123", public: false, matchType: "Bo1", assist: "Rehearsal", displayName: "Sam" });
      expect(server).toBe("wss://team.test/ws");
      expect(listing).toBeNull();
    });

    it("checks in while waiting, shows the invite link, and stops when the workspace closed the game", async () => {
      vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
      answers = [{ status: "open", invite: "https://ws.test/#/join/L1" }, { status: "closed" }];
      show("vs=teammate&match=bo3&lobby=L1&code=QWE123");
      await act(async () => {});
      await act(async () => { useMultiplayerStore.setState({ hostingStatus: "waiting", hostGameCode: "QWE123" }); });
      expect(calls[0]).toEqual({ url: "/api/auth/lobby", body: { id: "L1", status: "waiting" } });
      expect(await screen.findByText("ws.test/#/join/L1")).toBeInTheDocument();
      expect(document.title).toBe("Waiting for a teammate");
      await act(async () => { vi.advanceTimersByTime(15_000); });
      await act(async () => {});
      expect(cancelHosting).toHaveBeenCalled();
      expect(screen.getByText("This game is closed")).toBeInTheDocument();
    });

    it("says who joined and tells the workspace when the game starts", async () => {
      show("vs=teammate&match=bo3&lobby=L1&code=QWE123");
      await act(async () => {});
      await act(async () => { useMultiplayerStore.setState({ hostingStatus: "waiting", hostGameCode: "QWE123" }); });
      await act(async () => {
        useMultiplayerStore.setState({ playerSlots: [
          { playerId: 0, name: "Sam", kind: { type: "JoinedHuman" } },
          { playerId: 1, name: "Ana", kind: { type: "JoinedHuman" } },
        ] as never });
      });
      expect(screen.getByText("Ana joined")).toBeInTheDocument();
      expect(document.title).toBe("Ana joined");
      await act(async () => { useMultiplayerStore.setState({ hostingStatus: "idle", pendingGameRoute: "/game/x?mode=host" }); });
      expect(calls.at(-1)?.body).toEqual({ id: "L1", status: "started" });
    });

    it("joins a listed game by its code without looking at the server's list", async () => {
      show("vs=teammate&match=bo3&join=ABC123");
      const where = await screen.findByTestId("where");
      expect(where.textContent).toContain("mode=join");
      expect(where.textContent).toContain("code=ABC123");
      expect(where.textContent).toContain(`server=${encodeURIComponent("wss://team.test/ws")}`);
      expect(startHosting).not.toHaveBeenCalled();
      expect(listing).toBeNull();
    });
  });
});
