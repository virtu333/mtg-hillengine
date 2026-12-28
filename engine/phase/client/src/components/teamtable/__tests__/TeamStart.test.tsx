import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { LobbyGame } from "../../../adapter/types.ts";
import { ACTIVE_DECK_KEY, ACTIVE_GAME_KEY, saveDeckOrigins } from "../../../constants/storage.ts";
import { WS_SESSION_STORAGE_KEY } from "../../../services/multiplayerSession.ts";
import { loadActiveGame } from "../../../stores/gameStore.ts";
import { useMultiplayerStore, type LobbySource } from "../../../stores/multiplayerStore.ts";
import { findUnfinishedGame, joinable, TeamStart } from "../TeamStart.tsx";
import { rememberGameAddress, rememberGameCode } from "../gameAddress.ts";

vi.mock("../../../constants/storage.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../constants/storage.ts")>()),
  loadSavedDeck: (name: string) => (name === "Dimir Control (team)" ? { main_deck: [], sideboard: [] } : null),
}));

// The team feed as last fetched (the real cache lives in IndexedDB).
let cachedTeamFeed: unknown = null;
let cachedModernFeed: unknown = null;
vi.mock("../../../services/feedPersistence.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/feedPersistence.ts")>()),
  getCachedFeed: (id: string) => (id === "team-decks" ? cachedTeamFeed : id === "team-decks-modern" ? cachedModernFeed : null),
}));

vi.mock("../../../services/deckSubmission.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/deckSubmission.ts")>()),
  submitParsedDeck: async () => ({ main_deck: [], sideboard: [] }),
}));

vi.mock("../../../services/deckCompatibility.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/deckCompatibility.ts")>()),
  // The engine's coverage check: one card it may not play right.
  evaluateDeckCompatibility: async () => ({ coverage: { total_unique: 20, supported_unique: 19, unsupported_cards: [{ name: "Wish", gaps: [] }] } }),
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

  it("offers only games in the format the player came to play; a game with no format is Standard's", () => {
    expect(joinable(game({ format: "Modern" }), "Sam", "Modern")).toBe(true);
    expect(joinable(game({ format: "Standard" }), "Sam", "Modern")).toBe(false);
    expect(joinable(game({ format: "Modern" }), "Sam")).toBe(false);
    expect(joinable(game({ format: undefined }), "Sam", "Modern")).toBe(false);
    expect(joinable(game({ format: undefined }), "Sam", "Standard")).toBe(true);
  });

  it("plays the bot in the link's format, with open lists outside Standard", async () => {
    show("vs=bot&match=bo1&format=Modern&lists=closed");
    const where = await screen.findByTestId("where");
    expect(where.textContent).toContain("&format=Modern&");
    expect(decodeURIComponent(where.textContent ?? "")).not.toContain("lists=closed");
  });

  it("reads an unknown format as Standard", async () => {
    show("vs=goldfish&match=bo1&format=Vintage");
    const where = await screen.findByTestId("where");
    expect(where.textContent).toContain("&format=Standard&");
  });

  it("lists only teammates' games in the deck's format", async () => {
    show("vs=teammate&match=bo3&format=Modern");
    await act(async () => {});
    act(() => listing?.([game({ format: "Standard", host_name: "Ana" }), game({ format: "Modern", host_name: "Kai", game_code: "MOD123" })], source));
    expect(screen.getByText("Kai is waiting")).toBeInTheDocument();
    expect(screen.queryByText(/Ana/)).toBeNull();
  });

  it("goes straight into a game against the bot", async () => {
    show("vs=goldfish&match=bo1");
    const where = await screen.findByTestId("where");
    expect(where.textContent).toMatch(/^\/game\/[0-9a-f-]+\?mode=ai&difficulty=Goldfish&format=Standard&players=2&match=bo1$/);
  });

  it("carries open or closed lists into a bot game's match", async () => {
    show("vs=bot&match=bo3");
    expect((await screen.findByTestId("where")).textContent).toMatch(/&match=bo3&lists=open$/);
  });

  it("closed lists stay closed in a bot game", async () => {
    show("vs=bot&match=bo3&lists=closed");
    expect((await screen.findByTestId("where")).textContent).toMatch(/&match=bo3&lists=closed$/);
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
      // The page first checks this browser for an unfinished game.
      await act(async () => {});
      expect(screen.getByText("Getting your deck…")).toBeInTheDocument();
      cachedTeamFeed = feed("v2");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(screen.getByTestId("where").textContent).toMatch(/^\/game\//);
    });

    it("says the list is older than the pick when the feed never brings it", async () => {
      show("vs=goldfish&match=bo1&version=v2");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(31_000);
      });
      expect(screen.getByText(/older list of Dimir Control \(team\)/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });

    it("takes a Modern pick from the Modern team feed", async () => {
      saveDeckOrigins({ "Dimir Control (team)": "team-decks-modern" });
      cachedTeamFeed = null;
      cachedModernFeed = { ...feed("v7"), id: "team-decks-modern" };
      show("vs=goldfish&match=bo1&version=v7&format=Modern");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(screen.getByTestId("where").textContent).toContain("&format=Modern&");
      cachedModernFeed = null;
    });

    it("doesn't deal the bot a deck of the player's own that has the team deck's name", async () => {
      // The deck list shows the player's deck in place of the team's, so neither could be dealt as picked.
      saveDeckOrigins({});
      show("vs=bot&match=bo1&bot=Dimir+Control+%28team%29&botVersion=v1");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(screen.getByText(/You have another deck named Dimir Control \(team\), so the bot can't get the team's list/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });

    it("says when the bot's deck isn't in the team decks at all", async () => {
      cachedTeamFeed = { ...feed("v1"), decks: [] };
      show("vs=bot&match=bo1&bot=Izzet+%28team%29&botVersion=v1");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10_500);
      });
      expect(screen.getByText("Izzet (team) isn't in the team decks.")).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });

    it("waits for the bot's picked version, and doesn't start with an older one", async () => {
      show("vs=bot&match=bo1&bot=Dimir+Control+%28team%29&botVersion=v2");
      await act(async () => {});
      expect(screen.getByText("Getting the bot's deck…")).toBeInTheDocument();
      cachedTeamFeed = feed("v2");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("saved:Dimir Control (team)");
      cleanup();
      cachedTeamFeed = feed("v1");
      show("vs=bot&match=bo1&bot=Dimir+Control+%28team%29&botVersion=v2");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10_500);
      });
      expect(screen.getByText(/older list of Dimir Control \(team\) than the one you picked for the bot/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });

    it("says when the player's own deck has the name, since a reload can't bring the list", async () => {
      saveDeckOrigins({});
      show("vs=goldfish&match=bo1&version=v1");
      await act(async () => {});
      await act(async () => {
        await vi.advanceTimersByTimeAsync(31_000);
      });
      expect(screen.getByText(/You have another deck named Dimir Control \(team\)/)).toBeInTheDocument();
      expect(screen.queryByTestId("where")).toBeNull();
    });
  });

  it("deals the bot the deck picked in the workspace, or a random one", async () => {
    saveDeckOrigins({ "Dimir Control (team)": "team-decks" });
    show("vs=bot&match=bo1&bot=Dimir+Control+%28team%29");
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("saved:Dimir Control (team)");
    saveDeckOrigins({});
    cleanup();
    vi.useFakeTimers();
    show("vs=bot&match=bo1&bot=Izzet+%28team%29");
    // Not in this browser's team decks yet: it waits for the feed, then plays the feed entry.
    // (The page first checks this browser for an unfinished game.)
    await act(async () => {});
    expect(screen.getByText("Getting the bot's deck…")).toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(10_500);
    });
    vi.useRealTimers();
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("feed:team-decks:Izzet (team)");
    cleanup();
    vi.useFakeTimers();
    // In a Modern game the bot's deck comes from the Modern team feed.
    show("vs=bot&match=bo1&format=Modern&bot=Boros+Energy+%28Modern+gauntlet%29");
    await act(async () => {});
    await act(async () => {
      vi.advanceTimersByTime(10_500);
    });
    vi.useRealTimers();
    await screen.findByTestId("where");
    expect(loadActiveGame()?.aiSeats?.[0].deckId).toBe("feed:team-decks-modern:Boros Energy (Modern gauntlet)");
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
      expect(settings).toMatchObject({ requestedCode: "QWE123", public: false, matchType: "Bo1", assist: "Rehearsal", displayName: "Sam", loopDetection: { type: "Off" } });
      expect(server).toBe("wss://team.test/ws");
      expect(listing).toBeNull();
    });

    it("hosts in the link's format and says which cards may not work right", async () => {
      show("vs=teammate&match=bo3&format=Modern&lobby=L1&code=QWE123");
      await act(async () => {});
      const [settings] = startHosting.mock.calls[0];
      expect(settings.formatConfig.format).toBe("Modern");
      expect(settings.loopDetection).toEqual({ type: "Interactive" });
      expect(await screen.findByText("Wish may not work right.")).toBeInTheDocument();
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
      expect(calls.at(-1)?.body).toEqual({ id: "L1", status: "started", joiner: "Ana" });
    });

    it("gives up an older hosted room instead of announcing it as this game", async () => {
      useMultiplayerStore.setState({ hostingStatus: "waiting", hostGameCode: "OLD111" });
      show("vs=teammate&match=bo3&lobby=L1&code=QWE123");
      await act(async () => {});
      expect(cancelHosting).toHaveBeenCalledTimes(1);
      expect(startHosting).toHaveBeenCalledTimes(1);
      expect(calls).toEqual([]);
      // The old room comes back on a reconnect: still not announced.
      await act(async () => { useMultiplayerStore.setState({ hostingStatus: "waiting", hostGameCode: "OLD111" }); });
      expect(calls).toEqual([]);
    });

    it("opens the game under React's development double mount", async () => {
      render(
        <StrictMode>
          <MemoryRouter initialEntries={["/start?vs=teammate&match=bo3&lobby=L1&code=QWE123"]}>
            <Routes>
              <Route path="/start" element={<TeamStart />} />
              <Route path="*" element={<Where />} />
            </Routes>
          </MemoryRouter>
        </StrictMode>,
      );
      await act(async () => {});
      expect(startHosting).toHaveBeenCalledTimes(1);
    });

    it("says why the server refused the game", async () => {
      show("vs=teammate&match=bo3&lobby=L1&code=QWE123");
      await act(async () => {});
      expect(startHosting).toHaveBeenCalledTimes(1);
      await act(async () => { useMultiplayerStore.setState({ hostingStatus: "idle", hostingFailure: "This deck isn't legal." }); });
      expect(screen.getByRole("heading", { name: "Couldn't open the game" })).toBeInTheDocument();
      expect(screen.getByText("This deck isn't legal.")).toBeInTheDocument();
      useMultiplayerStore.setState({ hostingFailure: null });
    });

    it("doesn't open the game after the player left the page", async () => {
      let connected: (v: unknown) => void = () => {};
      useMultiplayerStore.setState({ ensureSubscriptionSocket: () => new Promise((r) => { connected = r; }) as never });
      show("vs=teammate&match=bo3&lobby=L1&code=QWE123");
      await act(async () => {});
      fireEvent.click(screen.getByText("Other ways to play"));
      await act(async () => { connected({ serverInfo: { mode: "Full" } }); });
      expect(startHosting).not.toHaveBeenCalled();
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

describe("team start page with a game in progress", () => {
  beforeEach(() => {
    localStorage.setItem(ACTIVE_DECK_KEY, "Dimir Control (team)");
    localStorage.setItem(ACTIVE_GAME_KEY, JSON.stringify({ id: "g-1", mode: "online", difficulty: "" }));
    localStorage.setItem(WS_SESSION_STORAGE_KEY, JSON.stringify({
      gameCode: "ABC123",
      playerToken: "t",
      fullKey: { game_code: "ABC123", generation: 1 },
      serverUrl: "wss://team.test/ws",
      timestamp: Date.now(),
    }));
    useMultiplayerStore.setState({ displayName: "Sam", hostingStatus: "idle", hostGameCode: null, startHosting: vi.fn() });
  });
  afterEach(() => {
    cleanup();
    localStorage.removeItem(ACTIVE_GAME_KEY);
    localStorage.removeItem(WS_SESSION_STORAGE_KEY);
  });

  it("offers the teammate game first and goes back to it", async () => {
    show("vs=goldfish&match=bo1");
    expect(await screen.findByText("You have a game in progress")).toBeTruthy();
    expect(screen.getByText(/Against a teammate\. Starting a new game leaves it unfinished\./)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Go back to it" }));
    expect((await screen.findByTestId("where")).textContent).toBe("/game/g-1?mode=host");
  });

  it("goes back with the address the game was opened with, and gives up the lobby seat it was taking", async () => {
    rememberGameAddress("g-1", "?mode=join&code=ABC123&assist=off");
    const calls: { url: string; body: string }[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, body: String(init?.body ?? "") });
      return new Response("{}", { headers: { "content-type": "application/json" } });
    }));
    show("vs=teammate&match=bo3&join=XYZ789&claim=c-2");
    fireEvent.click(await screen.findByRole("button", { name: "Go back to it" }));
    expect((await screen.findByTestId("where")).textContent).toBe("/game/g-1?mode=join&code=ABC123&assist=off");
    expect(calls).toEqual([{ url: "/api/auth/lobby/leave", body: JSON.stringify({ code: "XYZ789", claim: "c-2" }) }]);
    vi.unstubAllGlobals();
    localStorage.removeItem("team-game-address");
  });

  it("starts the new game when asked", async () => {
    show("vs=goldfish&match=bo1");
    fireEvent.click(await screen.findByRole("button", { name: "Start the new game" }));
    expect((await screen.findByTestId("where")).textContent).toMatch(/^\/game\/[0-9a-f-]+\?mode=ai&difficulty=Goldfish/);
  });

  it("ignores a team game whose result is already in", async () => {
    const session = JSON.parse(localStorage.getItem(WS_SESSION_STORAGE_KEY)!);
    localStorage.setItem(WS_SESSION_STORAGE_KEY, JSON.stringify({ ...session, terminalOnly: true }));
    expect(await findUnfinishedGame()).toBeNull();
  });
});

describe("team start page from the workspace's Rejoin link", () => {
  afterEach(() => {
    cleanup();
    localStorage.removeItem(ACTIVE_GAME_KEY);
    localStorage.removeItem(WS_SESSION_STORAGE_KEY);
  });

  it("goes straight back to the game", async () => {
    localStorage.setItem(ACTIVE_GAME_KEY, JSON.stringify({ id: "g-2", mode: "online", difficulty: "" }));
    localStorage.setItem(WS_SESSION_STORAGE_KEY, JSON.stringify({
      gameCode: "ABC123",
      playerToken: "t",
      fullKey: { game_code: "ABC123", generation: 1 },
      serverUrl: "wss://team.test/ws",
      timestamp: Date.now(),
    }));
    show("resume=1");
    expect((await screen.findByTestId("where")).textContent).toBe("/game/g-2?mode=host");
  });

  it("goes back only to the game the link names", async () => {
    localStorage.setItem(ACTIVE_GAME_KEY, JSON.stringify({ id: "g-2", mode: "online", difficulty: "" }));
    localStorage.setItem(WS_SESSION_STORAGE_KEY, JSON.stringify({
      gameCode: "ABC123",
      playerToken: "t",
      fullKey: { game_code: "ABC123", generation: 1 },
      serverUrl: "wss://team.test/ws",
      timestamp: Date.now(),
    }));
    show("resume=ZZZ999");
    expect(await screen.findByText("This browser has no game to go back to")).toBeTruthy();
    cleanup();
    show("resume=abc123");
    expect((await screen.findByTestId("where")).textContent).toBe("/game/g-2?mode=host");
  });

  it("doesn't send a Rejoin to another game's address when the saved seat is a newer game's", async () => {
    // The pointer and its address are match A (joined by AAA111); the seat token is match B's.
    localStorage.setItem(ACTIVE_GAME_KEY, JSON.stringify({ id: "g-a", mode: "online", difficulty: "" }));
    rememberGameAddress("g-a", "?mode=join&code=AAA111");
    localStorage.setItem(WS_SESSION_STORAGE_KEY, JSON.stringify({
      gameCode: "BBB222",
      playerToken: "t",
      fullKey: { game_code: "BBB222", generation: 1 },
      serverUrl: "wss://team.test/ws",
      timestamp: Date.now(),
    }));
    show("resume=BBB222");
    expect(await screen.findByText("This browser has no game to go back to")).toBeTruthy();
    // Once this browser knows which game page holds that seat, it goes there instead.
    cleanup();
    rememberGameAddress("g-b", "?mode=host&assist=off");
    rememberGameCode("g-b", "BBB222");
    show("resume=BBB222");
    expect((await screen.findByTestId("where")).textContent).toBe("/game/g-b?mode=host&assist=off");
    localStorage.removeItem("team-game-address");
  });

  it("says so when this browser has no game", async () => {
    show("resume=1");
    expect(await screen.findByText("This browser has no game to go back to")).toBeTruthy();
  });
});
