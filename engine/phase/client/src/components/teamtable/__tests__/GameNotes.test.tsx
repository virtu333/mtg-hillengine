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
  note?: string;
  lossReason?: string;
}

/** Requests that aren't for game notes (the opening-hand note below the game notes) answer "nothing saved". */
const elsewhere = (url: string) => !url.startsWith("/api/auth/game-notes");
const nothingSaved = () => Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve([]) });

/** The workspace: the GET answers when the test says so; PUTs are recorded. */
function workspace(saved: { game: number; note: string; lossReason?: string }[]) {
  let answer: (rows: unknown) => void = () => {};
  const puts: Put[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string, init?: RequestInit) => {
      if (elsewhere(url)) return nothingSaved();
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

/** The workspace mid-deploy: the first read of the saved notes fails with a 502, later reads work. */
function flakyWorkspace(saved: { game: number; note: string; lossReason?: string }[]) {
  const puts: Put[] = [];
  let reads = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string, init?: RequestInit) => {
      if (elsewhere(url)) return nothingSaved();
      if (init?.method === "PUT") {
        puts.push(JSON.parse(init.body as string) as Put);
        return Promise.resolve({ ok: true });
      }
      reads += 1;
      return Promise.resolve(
        reads === 1 ? { ok: false, status: 502 } : { ok: true, json: () => Promise.resolve(saved) },
      );
    }),
  );
  return { puts, reads: () => reads };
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

  // Outside review 2026-12-15: a 502 on the first read read as "no note", and
  // picking a reason then saved an empty note over the one already written.
  it("never blanks a saved note it couldn't read", async () => {
    const ws = flakyWorkspace([{ game: 1, note: "Kept a one-lander", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-12" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(ws.reads()).toBe(1);

    // The note box waits for the saved note: a note typed now would replace it unseen.
    expect(screen.getByRole("textbox")).toHaveAttribute("readonly");
    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toEqual([{ key: "ABCD-12", game: 1, lossReason: "Mulligans and draws" }]);

    // The read is tried again and the saved note shows; the picked reason stays.
    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(ws.reads()).toBe(2);
    expect(screen.getByRole("textbox")).toHaveValue("Kept a one-lander");
    expect(screen.getByRole("textbox")).not.toHaveAttribute("readonly");
    expect(screen.getByRole("button", { name: "Mulligans and draws" })).toHaveAttribute("aria-pressed", "true");
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.at(-1)).toEqual({ key: "ABCD-12", game: 1, note: "Kept a one-lander", lossReason: "Mulligans and draws" });
  });

  it("holds a note typed before a failed read until the saved note is read", async () => {
    const ws = flakyWorkspace([{ game: 1, note: "old", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-13" game={1} lost />);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "new" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toEqual([]);

    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(ws.reads()).toBe(2);
    expect(screen.getByRole("textbox")).toHaveValue("new");
    expect(ws.puts).toEqual([{ key: "ABCD-13", game: 1, note: "new", lossReason: "Matchup" }]);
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
