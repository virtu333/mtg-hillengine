import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { WebSocketAdapter } from "../../../adapter/ws-adapter.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { setTeamProfileName } from "../../../stores/teamIdentity.ts";
import { GameNotes, gameNotesKey } from "../GameNotes.tsx";

// Another tab's newer match: the session saved in storage, shared by every tab.
const savedSession = { gameCode: "NEW9", fullKey: { game_code: "NEW9", generation: 1 } };
// The opening-hand section below the notes reads and writes its own endpoint; its tests are in
// OpeningHand.test.tsx. Here it stays out of the way of the notes' fetch mocks.
vi.mock("../MulliganNotes.tsx", () => ({ MulliganNotes: () => null }));
vi.mock("../../../services/multiplayerSession.ts", () => ({ loadWsSession: () => savedSession }));

interface Put {
  key: string;
  game: number;
  note?: string;
  lossReason?: string;
}

type Row = { game: number; note: string; lossReason?: string };

/** A successful PUT on the workspace's rows: a field left out keeps what is saved (as the server does). */
function applyPut(rows: Row[], put: Put): void {
  const row = rows.find((r) => r.game === put.game);
  const next = { game: put.game, note: put.note ?? row?.note ?? "", lossReason: put.lossReason ?? row?.lossReason };
  if (row) Object.assign(row, next);
  else rows.push(next);
}

/**
 * The workspace: the GET answers when the test says so; PUTs are recorded (and
 * fail with `putOk: false`). With `stale`, a read answers with the rows as
 * they were before any save (one that reached the server ahead of a save).
 */
function workspace(saved: Row[], { putOk = true, stale = false } = {}) {
  const rows = saved.map((r) => ({ ...r }));
  let answer: () => void = () => {};
  const puts: Put[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        const put = JSON.parse(init.body as string) as Put;
        puts.push(put);
        if (putOk) applyPut(rows, put);
        return Promise.resolve({ ok: putOk, status: putOk ? 200 : 502 });
      }
      return new Promise((resolve) => {
        answer = () => resolve({ ok: true, status: 200, json: () => Promise.resolve(stale ? saved : rows.map((r) => ({ ...r }))) });
      });
    }),
  );
  return { puts, load: () => answer() };
}

/** The workspace mid-deploy: the first read of the saved notes fails with a 502, later reads work. */
function flakyWorkspace(saved: Row[]) {
  const rows = saved.map((r) => ({ ...r }));
  const puts: Put[] = [];
  let reads = 0;
  vi.stubGlobal(
    "fetch",
    vi.fn((_url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        const put = JSON.parse(init.body as string) as Put;
        puts.push(put);
        applyPut(rows, put);
        return Promise.resolve({ ok: true, status: 200 });
      }
      reads += 1;
      return Promise.resolve(
        reads === 1 ? { ok: false, status: 502 } : { ok: true, status: 200, json: () => Promise.resolve(rows.map((r) => ({ ...r }))) },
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

    // The reason saves on its own; the workspace keeps the note.
    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts).toEqual([{ key: "ABCD-3", game: 1, lossReason: "Mulligans and draws" }]);

    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("Kept a one-lander");
    expect(screen.getByRole("button", { name: "Mulligans and draws" })).toHaveAttribute("aria-pressed", "true");
    expect(ws.puts).toHaveLength(1);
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
    expect(ws.puts).toEqual([{ key: "ABCD-12", game: 1, lossReason: "Mulligans and draws" }]);
  });

  it("takes no typing while the saved note can't be read", async () => {
    const ws = flakyWorkspace([{ game: 1, note: "old", lossReason: "Matchup" }]);
    render(<GameNotes matchKey="ABCD-13" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("textbox")).toHaveAttribute("readonly");
    expect(screen.getByText("Couldn't load your saved note. Trying again…")).toBeInTheDocument();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "new" } });
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(ws.reads()).toBe(2);
    expect(screen.getByRole("textbox")).toHaveValue("old");
    expect(ws.puts).toEqual([]);
  });

  // Ready in sideboarding remounts the notes box; the saved copy it reads can
  // arrive before the save that just left.
  it("keeps what was just typed when the box remounts before the save lands", async () => {
    const ws = workspace([{ game: 1, note: "Flood" }], { stale: true });
    const first = render(<GameNotes matchKey="EFGH-1" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole("textbox")).toHaveValue("Flood");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    first.unmount();
    expect(ws.puts).toEqual([{ key: "EFGH-1", game: 1, note: "Flooded." }]);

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
    expect(first.puts).toEqual([{ key: "ABCD-11", game: 1, note: "Flooded." }]);

    const second = workspace([]);
    render(<GameNotes matchKey="ABCD-11" game={1} lost />);
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
    await act(async () => {
      second.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(second.puts).toEqual([{ key: "ABCD-11", game: 1, note: "Flooded." }]);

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
    expect(ws.puts).toEqual([{ key: "ABCD-9", game: 1, note: "Flooded twice." }]);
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
  it("sends a note this page couldn't save from the next box, before its read", async () => {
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
    // after a read, so it goes at once rather than waiting for this read.
    const ws = flakyWorkspace([{ game: 1, note: "" }]);
    render(<GameNotes matchKey="ABCD-15" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.click(screen.getByRole("button", { name: "Mulligans and draws" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toEqual([
      { key: "ABCD-15", game: 1, note: "Flooded." },
      { key: "ABCD-15", game: 1, lossReason: "Mulligans and draws" },
    ]);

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
    expect(ws.puts.filter((p) => p.key === "ABCD-18")).toEqual([{ key: "ABCD-18", game: 1, note: "Flooded." }]);
    const put = vi.mocked(fetch).mock.calls.find(([, init]) => init?.method === "PUT" && String(init.body).includes("ABCD-18"));
    expect(put?.[1]?.keepalive).toBe(true);
    // Not sent a second time once the delay runs out.
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts.filter((p) => p.key === "ABCD-18")).toHaveLength(1);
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
    expect(vi.mocked(fetch).mock.calls.filter(([, init]) => init?.method === "PUT")).toHaveLength(1);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(screen.getByRole("textbox")).toHaveValue("");
    const notes = vi
      .mocked(fetch)
      .mock.calls.filter(([, init]) => init?.method === "PUT")
      .map(([, init]) => JSON.parse(init?.body as string) as Put);
    // Game one's edit went to game one, at once as the box changed; game two got nothing.
    expect(notes).toEqual([{ key: "ABCD-21", game: 1, note: "game one, edited" }]);
  });

  /** PUTs wait for the test to answer them (`answer(i, ok)`, or a status); reads answer with `rows` at once. */
  function heldSaves(rows: Row[] = []) {
    const puts: Put[] = [];
    const answers: ((ok: boolean | number) => void)[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((_url: string, init?: RequestInit) => {
        if (init?.method === "PUT") {
          puts.push(JSON.parse(init.body as string) as Put);
          return new Promise((resolve) =>
            answers.push((ok) => resolve(typeof ok === "number" ? { ok: ok < 400, status: ok } : { ok, status: ok ? 200 : 502 })),
          );
        }
        return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(rows) });
      }),
    );
    const answer = async (i: number, ok: boolean | number = true) => {
      await act(async () => {
        answers[i](ok);
        await vi.advanceTimersByTimeAsync(0);
      });
    };
    return { puts, answer };
  }

  // Second fresh review: each box kept its own queue, so a box closed by Ready
  // sent its last text after the next box had saved newer text.
  it("keeps one save at a time for the game across a remount", async () => {
    const ws = heldSaves();
    const first = render(<GameNotes matchKey="ABCD-22" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "v1" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    // v1 is out and slow; v2 is typed and Ready closes the box at once.
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "v2" } });
    first.unmount();

    render(<GameNotes matchKey="ABCD-22" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(screen.getByRole("textbox")).toHaveValue("v2");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "v3" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1"]);

    await ws.answer(0);
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v3"]);
    expect(screen.queryByText("Saved to the workspace")).toBeNull();
    await ws.answer(1);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v3"]);
  });

  // Same review: a save that never answered held every later save behind it.
  it("gives up on a save that never answers and tries again with the latest text", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-23" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "v1" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "v2" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1"]);

    // v1 never answers: after the timeout it counts as failed.
    await act(async () => vi.advanceTimersByTimeAsync(9000));
    expect(screen.getByText("Couldn't save. Trying again…")).toBeInTheDocument();

    // Tried again on a timer with the latest text, with no typing; a second
    // failure in a row waits longer.
    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v2"]);
    await ws.answer(1, false);
    await act(async () => vi.advanceTimersByTimeAsync(9000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v2"]);
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v2", "v2"]);
    await ws.answer(2);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  it("asks to sign in when a save is refused, and saves once signed in again", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-24" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    await ws.answer(0, 401);
    expect(screen.getByText("Sign in to the workspace to save notes.")).toBeInTheDocument();

    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(ws.puts).toHaveLength(2);
    await ws.answer(1);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  // Same review: this page's last write always won over the saved copy, so a
  // newer note saved elsewhere stayed hidden and the next keystroke replaced it.
  it("shows a newer note saved elsewhere when the box opens again", async () => {
    const ws = workspace([]);
    const { unmount } = render(<GameNotes matchKey="ABCD-25" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "From the table." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toHaveLength(1);
    unmount();

    // Edited on another device since.
    const later = workspace([{ game: 1, note: "From the phone." }]);
    render(<GameNotes matchKey="ABCD-25" game={1} lost={false} />);
    await act(async () => {
      later.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("From the phone.");
    expect(later.puts).toEqual([]);
  });

  it("sends the waiting save at once when the page is hidden", async () => {
    const ws = workspace([]);
    render(<GameNotes matchKey="ABCD-26" game={1} lost={false} />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    visibility.mockRestore();
    expect(ws.puts.filter((p) => p.key === "ABCD-26")).toEqual([{ key: "ABCD-26", game: 1, note: "Flooded." }]);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts.filter((p) => p.key === "ABCD-26")).toHaveLength(1);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  // A read asked before a save was answered can be older than the save: this
  // page's text wins even though the save has since landed.
  it("keeps this page's text over a read asked before its save landed", async () => {
    const puts: Put[] = [];
    let answerPut: () => void = () => {};
    let answerRead: () => void = () => {};
    vi.stubGlobal(
      "fetch",
      vi.fn((_url: string, init?: RequestInit) => {
        if (init?.method === "PUT") {
          puts.push(JSON.parse(init.body as string) as Put);
          return new Promise((resolve) => (answerPut = () => resolve({ ok: true, status: 200 })));
        }
        // The server answered the read before the save reached it: the note as it was.
        return new Promise(
          (resolve) => (answerRead = () => resolve({ ok: true, status: 200, json: () => Promise.resolve([{ game: 1, note: "Flood" }]) })),
        );
      }),
    );
    const first = render(<GameNotes matchKey="ABCD-27" game={1} lost={false} />);
    await act(async () => {
      answerRead();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    first.unmount();
    expect(puts).toHaveLength(1);

    render(<GameNotes matchKey="ABCD-27" game={1} lost={false} />);
    await act(async () => {
      answerPut();
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      answerRead();
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole("textbox")).toHaveValue("Flooded.");
  });

  // Third fresh review: the copy sent when the page was hidden skipped the
  // queue, so an older save answered later could leave older text saved.
  it("sends the latest text last when the page is hidden with a save out", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-28" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "v1" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(box, { target: { value: "v2" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(box, { target: { value: "v3" } });
    window.dispatchEvent(new Event("pagehide"));
    const mine = () => ws.puts.filter((p) => p.key === "ABCD-28").map((p) => p.note);
    expect(mine()).toEqual(["v1", "v3"]);

    // The copy sent on hide lands first; v1 answers after it.
    await ws.answer(ws.puts.findIndex((p) => p.key === "ABCD-28" && p.note === "v3"));
    expect(screen.queryByText("Saved to the workspace")).toBeNull();
    await ws.answer(ws.puts.findIndex((p) => p.key === "ABCD-28" && p.note === "v1"));
    expect(mine()).toEqual(["v1", "v3", "v3"]);
    await ws.answer(ws.puts.length - 1);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  // Same review: a save sent as the box closed (Ready) was never tried again
  // when it failed and no box for that game opened afterwards.
  it("tries a failed save again after its box has closed", async () => {
    const ws = heldSaves();
    const { unmount } = render(<GameNotes matchKey="ABCD-29" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    unmount();
    expect(ws.puts).toEqual([{ key: "ABCD-29", game: 1, note: "Flooded." }]);
    await ws.answer(0, 502);

    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(ws.puts).toHaveLength(2);
    await ws.answer(1);
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(ws.puts).toHaveLength(2);
  });

  // Same review: one "unsent" flag covered both fields, so an unsent reason
  // made this page's old note win over a newer one saved on another device.
  it("keeps a newer note saved elsewhere while only this page's reason is unsent", async () => {
    const ws = heldSaves();
    const { unmount } = render(<GameNotes matchKey="ABCD-30" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "From the table." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    await ws.answer(0);
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    await ws.answer(1, 502);
    // Sent again as the box closes, and failing again.
    unmount();
    expect(ws.puts.map((p) => p.lossReason)).toEqual([undefined, "Matchup", "Matchup"]);
    await ws.answer(2, 502);

    const later = workspace([{ game: 1, note: "From the phone." }]);
    render(<GameNotes matchKey="ABCD-30" game={1} lost />);
    await act(async () => {
      later.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(screen.getByRole("textbox")).toHaveValue("From the phone.");
    expect(screen.getByRole("button", { name: "Matchup" })).toHaveAttribute("aria-pressed", "true");
    expect(later.puts).toEqual([{ key: "ABCD-30", game: 1, lossReason: "Matchup" }]);
  });

  it("never sends this page's saved note again before the box has read the newer one", async () => {
    const ws = workspace([]);
    const { unmount } = render(<GameNotes matchKey="ABCD-31" game={1} lost />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "From the table." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    unmount();

    // Edited on another device since; this box's first read fails.
    const later = flakyWorkspace([{ game: 1, note: "From the phone." }]);
    render(<GameNotes matchKey="ABCD-31" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(later.puts).toEqual([{ key: "ABCD-31", game: 1, lossReason: "Matchup" }]);
    await act(async () => vi.advanceTimersByTimeAsync(3000));
    expect(screen.getByRole("textbox")).toHaveValue("From the phone.");
  });

  it("stops trying when the workspace refuses the note itself", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-32" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    await ws.answer(0, 400);
    expect(screen.getByText("Couldn't save this note.")).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(ws.puts).toHaveLength(1);
    // The refused note doesn't ride along with a reason picked next.
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.at(-1)).toEqual({ key: "ABCD-32", game: 1, lossReason: "Matchup" });
  });

  it("reads the saved note again once a save works after a sign-out", async () => {
    let signedIn = false;
    vi.stubGlobal(
      "fetch",
      vi.fn((_url: string, init?: RequestInit) => {
        if (init?.method === "PUT") return Promise.resolve({ ok: true, status: 200 });
        return Promise.resolve(signedIn ? { ok: true, status: 200, json: () => Promise.resolve([{ game: 1, note: "old" }]) } : { ok: false, status: 401 });
      }),
    );
    render(<GameNotes matchKey="ABCD-33" game={1} lost />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByText("Sign in to the workspace to save notes.")).toBeInTheDocument();

    // Signed in again in another tab; a reason picked now saves, and the box opens at once.
    signedIn = true;
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(screen.queryByText("Sign in to the workspace to save notes.")).toBeNull();
    expect(screen.getByRole("textbox")).toHaveValue("old");
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  // Same review: a save was matched by its text, so typing A, AB, then A
  // again showed Saved when the first A was answered, with AB still to go.
  it("says Saved by what was written last, not by matching text", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-34" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "A" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(box, { target: { value: "AB" } });
    fireEvent.change(box, { target: { value: "A" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    await ws.answer(0);
    expect(screen.queryByText("Saved to the workspace")).toBeNull();
    expect(ws.puts.map((p) => p.note)).toEqual(["A", "A"]);
    await ws.answer(1);
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  it("sends only what changed, so a reason saved earlier isn't sent again with the note", async () => {
    const ws = workspace([]);
    render(<GameNotes matchKey="ABCD-35" game={1} lost />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "Flooded." } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts).toEqual([
      { key: "ABCD-35", game: 1, lossReason: "Matchup" },
      { key: "ABCD-35", game: 1, note: "Flooded." },
    ]);
  });

  // Final review: the copy sent on page hide wasn't waited for, so it could
  // land after the latest text and leave older text saved under "Saved".
  it("waits for the copy sent on page hide before the next save", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-36" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "v1" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(box, { target: { value: "v2" } });
    window.dispatchEvent(new Event("pagehide"));
    const mine = () => ws.puts.filter((p) => p.key === "ABCD-36").map((p) => p.note);
    const at = (note: string, nth = 0) => ws.puts.map((p, i) => (p.key === "ABCD-36" && p.note === note ? i : -1)).filter((i) => i >= 0)[nth];
    expect(mine()).toEqual(["v1", "v2"]);

    // v1 is answered while the copy is still out: nothing more goes yet.
    await ws.answer(at("v1"));
    fireEvent.change(box, { target: { value: "v3" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(mine()).toEqual(["v1", "v2"]);

    // The copy is answered: now the latest text goes, and only it.
    await ws.answer(at("v2"));
    expect(mine()).toEqual(["v1", "v2", "v3"]);
    expect(screen.queryByText("Saved to the workspace")).toBeNull();
    await ws.answer(at("v3"));
    expect(screen.getByText("Saved to the workspace")).toBeInTheDocument();
  });

  it("shows no loss reason when the saved copy has none, though this page picked one before", async () => {
    const ws = workspace([]);
    const { unmount } = render(<GameNotes matchKey="ABCD-37" game={1} lost />);
    await act(async () => {
      ws.load();
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(screen.getByRole("button", { name: "Matchup" }));
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    unmount();

    // Cleared on another device since: the workspace leaves the reason out.
    const later = workspace([{ game: 1, note: "" }]);
    render(<GameNotes matchKey="ABCD-37" game={1} lost />);
    await act(async () => {
      later.load();
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(screen.getByRole("button", { name: "Matchup" })).toHaveAttribute("aria-pressed", "false");
    expect(later.puts).toEqual([]);
  });

  it("waits out the retry delay even with an edit made while the save was out", async () => {
    const ws = heldSaves();
    render(<GameNotes matchKey="ABCD-38" game={1} lost={false} />);
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const box = screen.getByRole("textbox");
    fireEvent.change(box, { target: { value: "v1" } });
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    fireEvent.change(box, { target: { value: "v2" } });
    await act(async () => vi.advanceTimersByTimeAsync(100));
    await ws.answer(0, 502);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(ws.puts).toHaveLength(1);
    await act(async () => vi.advanceTimersByTimeAsync(1000));
    expect(ws.puts.map((p) => p.note)).toEqual(["v1", "v2"]);
  });
});
