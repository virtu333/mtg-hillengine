import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { WebSocketAdapter } from "../../../adapter/ws-adapter.ts";
import { useGameStore } from "../../../stores/gameStore.ts";
import { setTeamProfileName } from "../../../stores/teamIdentity.ts";
import { GameNotes, gameNotesKey } from "../GameNotes.tsx";

const savedSession = { gameCode: "OLD1", fullKey: { game_code: "OLD1", generation: 2 } };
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
    useGameStore.setState({ adapter: null });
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

  it("files notes only on the server game running now", () => {
    setTeamProfileName("Ana");
    // A bot game: the earlier teammate match's session is still saved.
    useGameStore.setState({ adapter: { type: "wasm" } as never });
    expect(gameNotesKey()).toBeNull();

    const running = (code: string) => Object.assign(Object.create(WebSocketAdapter.prototype), { _gameCode: code });
    useGameStore.setState({ adapter: running("NEW9") });
    expect(gameNotesKey()).toBeNull();

    useGameStore.setState({ adapter: running("OLD1") });
    expect(gameNotesKey()).toBe("OLD1-2");
  });
});
