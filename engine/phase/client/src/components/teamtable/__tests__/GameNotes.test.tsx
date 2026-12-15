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

/** The workspace: the GET answers when the test says so; PUTs are recorded (and fail with `putOk: false`). */
function workspace(saved: { game: number; note: string; lossReason?: string }[], { putOk = true } = {}) {
  let answer: (rows: unknown) => void = () => {};
  const puts: Put[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        puts.push(JSON.parse(init.body as string) as Put);
        return Promise.resolve({ ok: putOk });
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
    vi.fn((_url: string, init?: RequestInit) => {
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

  it("takes no typing while the saved note can't be read", async () => {
    const ws = flakyWorkspace([{ game: 1, note: "old", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-13" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("textbox")).toHaveAttribute("readonly");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "new" } });
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(ws.reads()).toBe(2);
    expect(screen.getByRole("textbox")).toHaveValue("old");
    expect(ws.puts).toEqual([]);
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
    // Typed, then Ready closed the box and its save failed.
    const first = workspace([], { putOk: false });
    const { unmount } = render(<GameNotes matchKey="ABCD-11" game={1} lost />);
    await act(async () => {
      first.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    unmount();
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(first.puts).toEqual([{ key: "ABCD-11", game: 1, note: "Flooded.", lossReason: "" }]);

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
  // Outside review 2026-12-15 (second round): typing while the saved note
  // was still loading replaced it, unseen, once it arrived.
  it("takes no typing until the saved note is read, so it can't be replaced unseen", async () => {
    const ws = workspace([{ game: 1, note: "old", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-14" game={1} lost />);
    const box = screen.getByRole("textbox");
    expect(box).toHaveAttribute("readonly");
    expect(box).toHaveAttribute("aria-busy", "true");
    expect(screen.getByText("Loading your saved note…")).toBeInTheDocument();
    fireEvent.change(box, { target: { value: "new" } });
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(box).toHaveValue("old");
    expect(box).not.toHaveAttribute("readonly");
    expect(screen.queryByText("Loading your saved note…")).toBeNull();
    expect(ws.puts.filter((p) => p.note === "new")).toEqual([]);
  });

  // Same review: a reason saved alone showed "Saved to the workspace" while
  // the note written earlier was still waiting to be sent.
  it("sends a note this page wrote along with a reason picked before the read", async () => {
    // A note this page wrote whose save failed, then the box closed.
    const first = workspace([], { putOk: false });
    const { unmount } = render(<GameNotes matchKey="ABCD-15" game={1} lost />);
    await act(async () => {
      first.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    unmount();
    await act(async () => vi.advanceTimersByTimeAsync(0));

    // The next box can't read the saved note at first. The note was written
    // after a read, so it goes with the reason rather than waiting.
    const ws = flakyWorkspace([{ game: 1, note: "" }]);
    render(<GameNotes matchKey="ABCD-15" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toEqual([{ key: "ABCD-15", game: 1, note: "Flooded.", lossReason: "Mulligans and draws" }]);

    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  // Fresh review of the fix: two saves in flight at once could land out of
  // order, and Saved could show for the older one.
  it("sends one save at a time and says Saved only for the latest text", async () => {
    const puts: Put[] = [];
    const answers: ((ok: boolean) => void)[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((_url: string, init?: RequestInit) => {
        if (init?.method === "PUT") {
          puts.push(JSON.parse(init.body as string) as Put);
          return new Promise((resolve) => answers.push((ok) => resolve({ ok, status: ok ? 200 : 502 })));
        }
        return Promise.resolve({ ok: true, json: () => Promise.resolve([]) });
      }),
    );
    render(<GameNotes matchKey="ABCD-16" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "Flooded" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(puts.map((p) => p.note)).toEqual(["Flooded"]);

    // More typing while that save is out: it waits for the first to answer.
    fireEvent.change(box, { target: { value: "Flooded twice" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(puts.map((p) => p.note)).toEqual(["Flooded"]);

    await act(async () => {
      answers[0](true);
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(puts.map((p) => p.note)).toEqual(["Flooded", "Flooded twice"]);
    expect(screen.queryByText("Saved to the workspace")).toBeNull();
    expect(screen.getByText("Saving…")).toBeInTheDocument();

    await act(async () => {
      answers[1](true);
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  it("sends a reason picked before the read when the box closes", async () => {
    const ws = workspace([{ game: 1, note: "Kept a one-lander" }]);
    const { unmount } = render(<GameNotes matchKey="ABCD-17" game={1} lost />);
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    unmount();
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(ws.puts).toEqual([{ key: "ABCD-17", game: 1, lossReason: "Matchup" }]);
    const put = vi.mocked(fetch).mock.calls.find(([, init]) => init?.method === "PUT");
    expect(put?.[1]?.keepalive).toBe(true);
  });

  it("sends the waiting save at once when the page closes", async () => {
    const ws = workspace([]);
    render(<GameNotes matchKey="ABCD-18" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    window.dispatchEvent(new Event("pagehide"));
    expect(ws.puts).toEqual([{ key: "ABCD-18", game: 1, note: "Flooded.", lossReason: "" }]);
    const put = vi.mocked(fetch).mock.calls.find(([, init]) => init?.method === "PUT");
    expect(put?.[1]?.keepalive).toBe(true);
    // Not sent a second time once the delay runs out.
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts).toHaveLength(1);
  });

  it("tries the read again when it never answers", async () => {
    let reads = 0;
    vi.stubGlobal(
      "fetch",
      vi.fn(() => {
        reads += 1;
        return reads === 1 ? new Promise(() => {}) : Promise.resolve({ ok: true, json: () => Promise.resolve([{ game: 1, note: "old" }]) });
      }),
    );
    render(<GameNotes matchKey="ABCD-19" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(7000));
    expect(reads).toBe(1);
    expect(screen.getByRole("textbox")).toHaveAttribute("readonly");
    await act(async () => vi.advanceTimersByTimeAsync(4500));
    expect(reads).toBe(2);
    expect(screen.getByRole("textbox")).toHaveValue("old");
    expect(screen.getByRole("textbox")).not.toHaveAttribute("readonly");
  });

  it("asks to sign in when the workspace session has ended", async () => {
    let signedIn = false;
    vi.stubGlobal(
      "fetch",
      vi.fn(() =>
        Promise.resolve(signedIn ? { ok: true, status: 200, json: () => Promise.resolve([{ game: 1, note: "old" }]) } : { ok: false, status: 401 }),
      ),
    );
    render(<GameNotes matchKey="ABCD-20" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByText("Sign in to the workspace to save notes.")).toBeInTheDocument();
    expect(screen.getByRole("textbox")).toHaveAttribute("readonly");

    // Signed in again (another tab): the next read opens the box.
    signedIn = true;
    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(screen.queryByText("Sign in to the workspace to save notes.")).toBeNull();
    expect(screen.getByRole("textbox")).toHaveValue("old");
  });

  it("starts afresh when the box moves to another game", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn((url: string) => Promise.resolve({ ok: true, json: () => Promise.resolve(url.includes("ABCD-21") ? [{ game: 1, note: "game one" }, { game: 2, note: "" }] : []) })),
    );
    const { rerender } = render(<GameNotes matchKey="ABCD-21" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("textbox")).toHaveValue("game one");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "game one, edited" } });

    rerender(<GameNotes matchKey="ABCD-21" game={2} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(screen.getByRole("textbox")).toHaveValue("");
    const notes = vi
      .mocked(fetch)
      .mock.calls.filter(([, init]) => init?.method === "PUT")
      .map(([, init]) => JSON.parse(init?.body as string) as Put);
    // Game one's edit went to game one, at once as the box changed; game two got nothing.
    expect(notes).toEqual([{ key: "ABCD-21", game: 1, note: "game one, edited", lossReason: "" }]);
  });
});
