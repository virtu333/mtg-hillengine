import "fake-indexeddb/auto";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { DecisionLines, DecisionRecordingOptions } from "../../../adapter/engine-worker-client.ts";
import { BOT_GAMES_URL, flushBotGameLog, sendPendingBotGameLogs } from "../botGameLog.ts";

/**
 * A stand-in for the engine worker: hands out queued lines, and restarts (empty) when the page
 * reloads, the way the WASM recorder does.
 */
function fakeEngine() {
  const engine = {
    recording: false,
    game: null as string | null,
    ended: false,
    pending: "",
    starts: [] as DecisionRecordingOptions[],
    write(lines: string, ended = false) {
      this.pending += lines;
      this.ended ||= ended;
    },
    reload() {
      this.recording = false;
      this.pending = "";
    },
    async takeDecisionLines(): Promise<DecisionLines> {
      const out = { lines: this.pending, ended: this.ended, recording: this.recording, game: this.game };
      this.pending = "";
      return out;
    },
    async startDecisionRecording(options: DecisionRecordingOptions) {
      this.starts.push(options);
      this.recording = true;
      this.game = options.game;
    },
  };
  return engine;
}

const OPTIONS = { seats: [{ name: "Sam" }, { name: "Bot", bot: "VeryHard" }] };

async function bodyText(init: RequestInit): Promise<string> {
  const body = init.body as ArrayBuffer;
  const stream = new Blob([body]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Response(stream).text();
}

let game = 0;
const nextGame = () => `game-${++game}`;

afterEach(() => {
  vi.unstubAllGlobals();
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

    await flushBotGameLog(engine, id, OPTIONS);
    expect(engine.starts).toEqual([{ ...OPTIONS, game: id, resumed: false }]);
    engine.write('{"t":"start"}\n{"t":"snap"}\n{"t":"act","i":1}\n');
    await flushBotGameLog(engine, id, OPTIONS);

    // Reload: the engine lost its recorder (and anything not yet taken).
    engine.reload();
    await flushBotGameLog(engine, id, OPTIONS);
    expect(engine.starts[1]).toEqual({ ...OPTIONS, game: id, resumed: true });
    engine.write('{"t":"snap"}\n{"t":"act","i":2}\n');
    await flushBotGameLog(engine, id, OPTIONS);
    expect(posts).toHaveLength(0);

    engine.write('{"t":"act","i":3}\n{"t":"end"}\n', true);
    await flushBotGameLog(engine, id, OPTIONS);
    expect(posts).toHaveLength(1);
    expect(await bodyText(posts[0])).toBe(
      '{"t":"start"}\n{"t":"snap"}\n{"t":"act","i":1}\n{"t":"snap"}\n{"t":"act","i":2}\n{"t":"act","i":3}\n{"t":"end"}\n',
    );
    expect((posts[0].headers as Record<string, string>)["content-type"]).toBe("application/gzip");

    // Later updates of the finished game (and a reload of its game-over screen) send nothing again.
    await flushBotGameLog(engine, id, OPTIONS);
    engine.reload();
    await flushBotGameLog(engine, id, OPTIONS);
    await sendPendingBotGameLogs();
    expect(posts).toHaveLength(1);
  });

  it("keeps a log the workspace could not take and sends it on a later visit", async () => {
    // Server down, signed out, offline, then taken.
    const statuses = [503, 401, 0, 201];
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      posts.push(url);
      const status = statuses.shift()!;
      if (status === 0) throw new TypeError("network down");
      return new Response(null, { status });
    }));
    const id = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, id, OPTIONS);
    engine.write('{"t":"start"}\n{"t":"end"}\n', true);
    await flushBotGameLog(engine, id, OPTIONS);
    for (let i = 0; i < 4; i++) await sendPendingBotGameLogs();
    expect(posts).toEqual(Array(4).fill(`${BOT_GAMES_URL}?game=${id}`));
  });

  it("files lines under the game the engine recorded, when the page has already moved on", async () => {
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      posts.push(url);
      return new Response(null, { status: 201 });
    }));
    const first = nextGame();
    const second = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, first, OPTIONS);
    engine.write('{"t":"start"}\n{"t":"act"}\n{"t":"end"}\n', true);
    // The page shows the next game before the engine has installed it.
    await flushBotGameLog(engine, second, OPTIONS);
    expect(posts).toEqual([`${BOT_GAMES_URL}?game=${first}`]);
  });

  it("drops a log the workspace refuses, and an unfinished one left for a week", async () => {
    const posts: string[] = [];
    vi.stubGlobal("fetch", vi.fn(async (url: string) => {
      posts.push(url);
      return new Response(null, { status: 400 });
    }));
    const refused = nextGame();
    const engine = fakeEngine();
    await flushBotGameLog(engine, refused, OPTIONS);
    engine.write('{"t":"start"}\n{"t":"end"}\n', true);
    await flushBotGameLog(engine, refused, OPTIONS);
    await sendPendingBotGameLogs();
    expect(posts).toHaveLength(1);

    const left = nextGame();
    const other = fakeEngine();
    await flushBotGameLog(other, left, OPTIONS);
    other.write('{"t":"start"}\n{"t":"act"}\n');
    await flushBotGameLog(other, left, OPTIONS);
    await sendPendingBotGameLogs(Date.now() + 8 * 24 * 60 * 60 * 1000);
    // Gone: a fresh engine for that game starts a new log rather than continuing it.
    const fresh = fakeEngine();
    await flushBotGameLog(fresh, left, OPTIONS);
    expect(fresh.starts[0].resumed).toBe(false);
    expect(posts).toHaveLength(1);
  });
});
