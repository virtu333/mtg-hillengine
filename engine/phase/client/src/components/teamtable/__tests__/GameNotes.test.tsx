import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { WebSocketAdapter } from "../../../adapter/ws-adapter.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { setTeamProfileName } from "../../../stores/teamIdentity.ts";
import { GameNotes, gameNotesKey } from "../GameNotes.tsx";

// Another tab's newer match: the session saved in storage, shared by every tab.
const savedSession = { gameCode: "NEW9", fullKey: { game_code: "NEW9", generation: 1 } };
vi.mock("../../../services/multiplayerSession.ts", () => ({ loadWsSession: () => savedSession }));

interface Put {
  key: string;
  game: number;
  note: string;
  lossReason: string;
}

/** The workspace: the GET answers when the test says so; PUTs are recorded. */
function workspace(saved: { game: number; note: string; lossReason?: string }[]) {
  let answer: (rows: unknown) => void = () => {};
  const puts: Put[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        puts.push(JSON.parse(init.body as string) as Put);
        return Promise.resolve({ ok: true });
      }
      return new Promise((resolve) => {
        answer = () => resolve({ ok: true, json: () => Promise.resolve(saved) });
      });
    }),
  );
  return { puts, load: () => answer(saved) };
}

describe("game notes", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    setTeamProfileName(null);
    useGameStore.setState({ adapter: null, gameMode: null });
    sessionStorage.clear();
  });

  it("keeps the saved note when a loss reason is picked before it loads", async () => {
    const ws = workspace([{ game: 1, note: "Kept a one-lander" }]);
    render(<GameNotes matchKey="ABCD-3" game={1} lost />);

    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts).toEqual([]);

    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("Kept a one-lander");
    expect(ws.puts).toEqual([{ key: "ABCD-3", game: 1, note: "Kept a one-lander", lossReason: "Mulligans and draws" }]);
  });

  it("keeps what was typed before the saved note loads", async () => {
    const ws = workspace([{ game: 1, note: "old", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-4" game={1} lost />);

    fireEvent.change(screen.getByRole("textbox"), { target: { value: "new" } });
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("new");
    expect(ws.puts).toEqual([{ key: "ABCD-4", game: 1, note: "new", lossReason: "Matchup" }]);
  });

  // Ready in sideboarding remounts the notes box; the saved copy it reads can
  // arrive before the save that just left.
  it("keeps what was just typed when the box remounts before the save lands", async () => {
    const ws = workspace([]);
    const first = render(<GameNotes matchKey="EFGH-1" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    first.unmount();

    render(<GameNotes matchKey="EFGH-1" game={1} lost={false} />);
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
  });

  const running = (code: string | null, generation = 1) =>
    Object.assign(Object.create(WebSocketAdapter.prototype), {
      _gameCode: code,
      _playerId: code && 0,
      playerToken: code && "token",
      fullSessionKey: code && { game_code: code, generation },
    });

  it("files notes on this page's own server game, whatever another tab saved", () => {
    setTeamProfileName("Ana");
    // A bot game: a teammate match's session is still saved.
    useGameStore.setState({ adapter: { type: "wasm" } as never, gameMode: "ai" });
    expect(gameNotesKey()).toBeNull();
    // The desktop app runs bot games through a socket of their own: still no match.
    useGameStore.setState({ adapter: running("BOT1"), gameMode: "native-ai" });
    expect(gameNotesKey()).toBeNull();

    // This tab plays OLD1 while storage holds NEW9 from another tab.
    useGameStore.setState({ adapter: running("OLD1", 2), gameMode: "online" });
    expect(gameNotesKey()).toBe("OLD1-2");

    // Reloading the finished match brings back only its result: this tab's key for the page.
    useGameStore.setState({ adapter: null, gameMode: "online" });
    expect(gameNotesKey()).toBe("OLD1-2");
    // Another page (a new match) has none yet.
    window.history.pushState({}, "", "/game/another");
    expect(gameNotesKey()).toBeNull();
    window.history.pushState({}, "", "/");

    // A server adapter that hasn't joined yet has no match.
    sessionStorage.clear();
    useGameStore.setState({ adapter: running(null), gameMode: "online" });
    expect(gameNotesKey()).toBeNull();
  });

  it("sends text a closed box never got to send from the next box", async () => {
    // Typed before the saved note loaded, then Ready closed the box.
    const first = workspace([]);
    const { unmount } = render(<GameNotes matchKey="ABCD-11" game={1} lost />);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    unmount();
    expect(first.puts).toEqual([]);

    const second = workspace([]);
    render(<GameNotes matchKey="ABCD-11" game={1} lost />);
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
    await act(async () => {
      second.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(second.puts).toEqual([{ key: "ABCD-11", game: 1, note: "Flooded.", lossReason: "" }]);

    // Sent: a later box doesn't send it again.
    cleanup();
    const third = workspace([{ game: 1, note: "Flooded." }]);
    render(<GameNotes matchKey="ABCD-11" game={1} lost />);
    await act(async () => {
      third.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(third.puts).toEqual([]);
  });

  it("never clears a recorded loss reason when this screen doesn't know the game was lost", async () => {
    const ws = workspace([{ game: 1, note: "Flooded.", lossReason: "Mulligans and draws" }]);
    render(<GameNotes matchKey="ABCD-9" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded twice." } });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(ws.puts.at(-1)).toEqual({ key: "ABCD-9", game: 1, note: "Flooded twice.", lossReason: "Mulligans and draws" });
  });
});
