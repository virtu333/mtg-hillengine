import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { LobbyGame } from "../../../adapter/types.ts";
import { ACTIVE_DECK_KEY } from "../../../constants/storage.ts";
import { useMultiplayerStore, type LobbySource } from "../../../stores/multiplayerStore.ts";
import { joinable, TeamStart } from "../TeamStart.tsx";

vi.mock("../../../constants/storage.ts", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../constants/storage.ts")>()),
  loadSavedDeck: (name: string) => (name === "Dimir Control (team)" ? { main_deck: [], sideboard: [] } : null),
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
});
