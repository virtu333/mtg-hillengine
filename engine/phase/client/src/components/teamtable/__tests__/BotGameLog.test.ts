import "fake-indexeddb/auto";
import { clear, createStore } from "idb-keyval";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { DecisionLines, DecisionRecordingOptions } from "../../../adapter/engine-worker-client.ts";
import { saveActiveGame } from "../../../services/gamePersistence.ts";
import { BOT_GAMES_URL, flushBotGameLog, launchedBot, sendPendingBotGameLogs } from "../botGameLog.ts";

/**
 * A stand-in for the engine worker: hands out queued lines, and restarts (empty) when the page
 * reloads, the way the WASM recorder does.
 */
function fakeEngine() {
  const engine = {
    recording: false,
    game: null as string | null,
    ended: false,
    edited: false,
    pending: "",
    starts: [] as DecisionRecordingOptions[],
    write(lines: string, ended = false) {
      this.pending += lines;
      this.ended ||= ended;
    },
    reload() {
      this.recording = false;
      this.edited = false;
      this.pending = "";
    },
    async takeDecisionLines(): Promise<DecisionLines> {
      const out = { lines: this.pending, ended: this.ended, recording: this.recording, game: this.game, edited: this.edited };
      this.pending = "";
      return out;
    },
    async startDecisionRecording(options: DecisionRecordingOptions) {
      this.starts.push(options);
      this.recording = true;
      this.game = options.game;
      this.edited = options.edited ?? false;
    },
  };
  return engine;
}

const SEATS = { seats: [{ name: "Sam" }, { name: "Bot", bot: "VeryHard" }] };
const SAM = { ...SEATS, owner: "Sam" };
const ANA = { ...SEATS, owner: "Ana" };

async function bodyText(init: RequestInit): Promise<string> {
  const body = init.body as ArrayBuffer;
  const stream = new Blob([body]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Response(stream).text();
}

let game = 0;
const nextGame = () => `game-${++game}`;

/** A fetch that answers each call with the next status (0: the network fails). */
function answering(statuses: number[], posts: string[] = []) {
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    posts.push(url);
    const status = statuses.shift() ?? 201;
    if (status === 0) throw new TypeError("network down");
    return new Response(null, { status });
  }));
  return posts;
}

/** Play `id` to its end on a fresh engine, as `owner`. */
async function finishedGame(id: string, options = SAM) {
  const engine = fakeEngine();
  await flushBotGameLog(engine, id, options);
  engine.write('{"t":"start"}\n{"t":"end"}\n', true);
  await flushBotGameLog(engine, id, options);
  return engine;
}

afterEach(async () => {
  // Every test starts with an empty store: an earlier test's logs would be sent by a later one.
  await clear(createStore("phase-bot-game-logs", "logs"));
  vi.unstubAllGlobals();
  localStorage.clear();
});

describe("bot game decision logs", () => {
  it("keeps the log across a reload and sends it once, whole and in order, when the match ends", async () => {
    const posts: RequestInit[] = [];
    vi.stubGlobal("fetch", vi.fn(async (_url: string, init: RequestInit) => {
      posts.push(init);
      return new Response(null, { status: 201 });
    }));
    const id = nextGame();
    const engine = fakeEngine();

    await flushBotGameLog(engine, id, SAM);
    expect(engine.starts).toEqual([{ ...SEATS, game: id, resumed: false, edited: false }]);
    engine.write('{"t":"start"}\n{"t":"snap"}\n{"t":"act","i":1}\n');
    await flushBotGameLog(engine, id, SAM);

    // Reload: the engine lost its recorder (and anything not yet taken).
    engine.reload();
    await flushBotGameLog(engine, id, SAM);
    expect(engine.starts[1]).toEqual({ ...SEATS, game: id, resumed: true, edited: false });
    engine.write('{"t":"snap"}\n{"t":"act","i":2}\n');
    await flushBotGameLog(engine, id, SAM);
    expect(posts).toHaveLength(0);

    engine.write('{"t":"act","i":3}\n{"t":"end"}\n', true);
    await flushBotGameLog(engine, id, SAM);
    await vi.waitFor(() => expect(posts).toHaveLength(1));
    expect(await bodyText(posts[0])).toBe(
      '{"t":"start"}\n{"t":"snap"}\n{"t":"act","i":1}\n{"t":"snap"}\n{"t":"act","i":2}\n{"t":"act","i":3}\n{"t":"end"}\n',
    );
    expect((posts[0].headers as Record<string, string>)["content-type"]).toBe("application/gzip");

    // Later updates of the finished game, and a reload of its game-over screen, neither send it
    // again nor start a new recording of it.
    await flushBotGameLog(engine, id, SAM);
    engine.reload();
    await flushBotGameLog(engine, id, SAM);
    await sendPendingBotGameLogs("Sam");
    expect(posts).toHaveLength(1);
    expect(engine.starts).toHaveLength(2);
  });

  it("keeps a log the workspace could not take and sends it on a later visit", async () => {
    // Server down, signed out, offline, then taken.
    const posts = answering([503, 401, 0, 201]);
    const id = nextGame();
    await finishedGame(id);
    await vi.waitFor(() => expect(posts).toHaveLength(1));
    for (let i = 0; i < 3; i++) await sendPendingBotGameLogs("Sam");
    expect(posts).toEqual(Array(4).fill(`${BOT_GAMES_URL}?game=${id}`));
    await sendPendingBotGameLogs("Sam");
    expect(posts).toHaveLength(4);
  });

  it("sends a log only on its own player's visits", async () => {
    // Sam finishes offline; Ana uses the same browser next.
    const posts = answering([0]);
    const id = nextGame();
    await finishedGame(id);
    await vi.waitFor(() => expect(posts).toHaveLength(1));
    await sendPendingBotGameLogs("Ana");
    expect(posts).toHaveLength(1);
    // Ana can't continue Sam's game's log either.
    const engine = fakeEngine();
    await flushBotGameLog(engine, id, ANA);
    expect(engine.starts).toHaveLength(0);
    await sendPendingBotGameLogs("Sam");
    expect(posts).toHaveLength(2);
  });

  it("records a new game while an earlier log's send hangs", async () => {
    const hung = vi.fn(() => new Promise<Response>(() => undefined));
    vi.stubGlobal("fetch", hung);
    await finishedGame(nextGame());
    // The send is under way (and stays so: it never reaches a later test's fetch).
    await vi.waitFor(() => expect(hung).toHaveBeenCalledTimes(1));
    const next = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, next, SAM);
    expect(engine.starts).toEqual([{ ...SEATS, game: next, resumed: false, edited: false }]);
  });

  it("files lines under the game the engine recorded, when the page has already moved on", async () => {
    const posts = answering([]);
    const first = nextGame();
    const second = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, first, SAM);
    engine.write('{"t":"start"}\n{"t":"act"}\n{"t":"end"}\n', true);
    // The page shows the next game before the engine has installed it.
    await flushBotGameLog(engine, second, SAM);
    await vi.waitFor(() => expect(posts).toEqual([`${BOT_GAMES_URL}?game=${first}`]));
  });

  it("carries an edit through a reload", async () => {
    answering([]);
    const id = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, id, SAM);
    engine.write('{"t":"start"}\n{"t":"act"}\n');
    engine.edited = true;
    await flushBotGameLog(engine, id, SAM);
    engine.reload();
    await flushBotGameLog(engine, id, SAM);
    expect(engine.starts[1]).toMatchObject({ resumed: true, edited: true });
  });

  it("drops a log the workspace refuses, and an unfinished one left for a week", async () => {
    const posts = answering([400]);
    await finishedGame(nextGame());
    await vi.waitFor(() => expect(posts).toHaveLength(1));
    await sendPendingBotGameLogs("Sam");
    expect(posts).toHaveLength(1);

    const left = nextGame();
    const other = fakeEngine();
    await flushBotGameLog(other, left, SAM);
    other.write('{"t":"start"}\n{"t":"act"}\n');
    await flushBotGameLog(other, left, SAM);
    await sendPendingBotGameLogs("Sam", Date.now() + 8 * 24 * 60 * 60 * 1000);
    // Gone: a fresh engine for that game starts a new log rather than continuing it.
    const fresh = fakeEngine();
    await flushBotGameLog(fresh, left, SAM);
    expect(fresh.starts[0].resumed).toBe(false);
    expect(posts).toHaveLength(1);
  });

  it("takes the bot from the game's own address, not from another tab's saved game", () => {
    const search = new URLSearchParams("mode=ai&difficulty=VeryHard%2Bread%3Dstandard&players=2");
    // Another tab started a goldfish game since.
    saveActiveGame({ id: "other", mode: "ai", difficulty: "Goldfish", aiSeats: [{ difficulty: "Goldfish" }] });
    expect(launchedBot("this", search, null)).toEqual({ bot: "VeryHard+read=standard" });
    expect(launchedBot("this", search, { aiSeats: [{ difficulty: "Hard" }] })).toEqual({ bot: "Hard" });
    expect(launchedBot("this", new URLSearchParams("mode=ai&difficulty=Goldfish"), null)).toBeNull();
    expect(launchedBot("this", new URLSearchParams("mode=online"), null)).toBeNull();
  });
});
