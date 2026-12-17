import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WaitingFor } from "../../../adapter/types.ts";
import { loadActiveGame, saveActiveGame, useGameStore } from "../../../stores/gameStore.ts";
import { useMultiplayerStore } from "../../../stores/multiplayerStore.ts";
import { buildGameState, buildPlayer } from "../../../test/factories/gameStateFactory.ts";
import { TableGameOver } from "../TableGameOver.tsx";

vi.mock("../GameNotes.tsx", async (orig) => ({
  ...(await orig<typeof import("../GameNotes.tsx")>()),
  gameNotesKey: () => "ABCD-3",
}));

function over(winner: number | null) {
  const waitingFor: WaitingFor = { type: "GameOver", data: { winner } };
  const state = buildGameState({
    players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
    waiting_for: waitingFor,
    match_score: { p0_wins: 1, p1_wins: 2, draws: 0 },
    match_config: { match_type: "Bo3" } as never,
    game_number: 3,
    turn_number: 9,
  });
  useGameStore.setState({ gameMode: "online", gameState: state, waitingFor });
}

function show(mode: string, state?: unknown) {
  return render(
    <MemoryRouter initialEntries={[{ pathname: "/game/x", search: `?mode=${mode}`, state }]}>
      <TableGameOver opponent={1} opponentName="Ana" />
    </MemoryRouter>,
  );
}

describe("team table game over", () => {
  const fetchMock = vi.fn((_url: string, _init?: RequestInit) => Promise.resolve(new Response("[]", { status: 200 })));
  beforeEach(() => {
    vi.useFakeTimers();
    fetchMock.mockClear();
    vi.stubGlobal("fetch", fetchMock);
    useMultiplayerStore.setState({ activePlayerId: 0 });
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("names the match winner and saves notes and the loss reason to the workspace", async () => {
    over(1);
    show("online");
    expect(screen.getByText("Ana won the match 2–1")).toBeInTheDocument();
    // The note box takes typing once the earlier note (none here) has loaded.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Notes on game 3" }), { target: { value: "Flooded." } });
    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    // Saved after the save delay.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    const put = fetchMock.mock.calls.find(([, init]) => init?.method === "PUT");
    expect(put?.[0]).toBe("/api/auth/game-notes");
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ key: "ABCD-3", game: 3, note: "Flooded.", lossReason: "Mulligans and draws" });
  });

  it("asks no loss reason of the winner, and offers no notes against the AI", () => {
    over(0);
    const { unmount } = show("online");
    expect(screen.getByText("You won the match 2–1")).toBeInTheDocument();
    expect(screen.queryByText("Why you lost")).toBeNull();
    unmount();
    show("ai");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("button", { name: "Play again" })).toBeInTheDocument();
  });

  it("keeps the bot's chosen deck for Play again, and lets a Random seat deal again", () => {
    saveActiveGame({
      id: "x", mode: "ai", difficulty: "Medium",
      aiSeats: [{ difficulty: "Medium", deckId: "saved:Dimir Control (team)", deckName: "Dimir Control (team)" }, { difficulty: "Medium", deckId: null, deckName: "Izzet (team)" }],
    });
    over(0);
    useGameStore.setState({ gameId: "x" });
    show("ai");
    fireEvent.click(screen.getByRole("button", { name: "Play again" }));
    const next = loadActiveGame();
    expect(next?.id).not.toBe("x");
    expect(next?.aiSeats).toEqual([
      { difficulty: "Medium", deckId: "saved:Dimir Control (team)" },
      { difficulty: "Medium", deckId: null },
    ]);
  });

  it("keeps this game's bot when another tab started a bot game meanwhile", () => {
    // Outside review 2026-12-16: the saved game is shared by every tab, so Play again took the
    // other tab's bot deck and difficulty.
    saveActiveGame({ id: "other-tab", mode: "ai", difficulty: "Goldfish", aiSeats: [{ difficulty: "Goldfish", deckId: null }] });
    over(0);
    useGameStore.setState({ gameId: "x" });
    show("ai", { aiSeats: [{ difficulty: "Hard", deckId: "saved:Dimir Control (team)" }] });
    fireEvent.click(screen.getByRole("button", { name: "Play again" }));
    const next = loadActiveGame();
    expect(next?.id).not.toBe("other-tab");
    expect(next?.difficulty).toBe("Hard");
    expect(next?.aiSeats).toEqual([{ difficulty: "Hard", deckId: "saved:Dimir Control (team)" }]);
  });

  it("offers notes in teammate games, which run as host and join", () => {
    over(1);
    for (const mode of ["host", "join"]) {
      const { unmount } = show(mode);
      expect(screen.getByRole("textbox", { name: "Notes on game 3" })).toBeInTheDocument();
      expect(screen.getByText("Why you lost")).toBeInTheDocument();
      unmount();
    }
  });

  it("names a conceded match apart from the games played", () => {
    const waitingFor: WaitingFor = { type: "GameOver", data: { winner: 0 } };
    useGameStore.setState({
      gameMode: "online",
      waitingFor,
      gameState: buildGameState({
        players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
        waiting_for: waitingFor,
        match_score: { p0_wins: 2, p1_wins: 0, draws: 0 },
        match_forfeit_result: { winner: 0, forfeiting_player: 1, cause: "MatchConcede" },
        match_config: { match_type: "Bo3" } as never,
        game_number: 1,
        turn_number: 4,
      }),
    });
    show("host");
    expect(screen.getByText("You won the match")).toBeInTheDocument();
    expect(screen.getByText("Ana conceded · Games 1–0")).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Notes on game 1" })).toBeInTheDocument();
    expect(screen.queryByText("Why you lost")).toBeNull();
  });

  it("puts notes on the last game played when the match is conceded while sideboarding", () => {
    const waitingFor: WaitingFor = { type: "GameOver", data: { winner: 0 } };
    useGameStore.setState({
      gameMode: "online",
      waitingFor,
      gameState: buildGameState({
        players: [buildPlayer({ id: 0 }), buildPlayer({ id: 1 })],
        waiting_for: waitingFor,
        match_score: { p0_wins: 2, p1_wins: 1, draws: 0 },
        match_games: [{ game_number: 1, starting_player: 0, winner: 1, turns: 11 }],
        match_forfeit_result: { winner: 0, forfeiting_player: 1, cause: "MatchConcede", between_games: true },
        match_config: { match_type: "Bo3" } as never,
        game_number: 2,
        turn_number: 11,
      }),
    });
    show("join");
    expect(screen.getByText("You won the match")).toBeInTheDocument();
    expect(screen.getByText("Ana conceded · Games 0–1")).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Notes on game 1" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Notes on game 2" })).toBeNull();
    // You lost game 1, so it asks why.
    expect(screen.getByText("Why you lost")).toBeInTheDocument();
  });

  it("folds into a pill to look at the board", () => {
    over(0);
    show("online");
    fireEvent.click(screen.getByRole("button", { name: "Look at the board" }));
    fireEvent.click(screen.getByRole("button", { name: /Show result/ }));
    expect(screen.getByRole("dialog", { name: "You won the match 2–1" })).toBeInTheDocument();
  });
});
