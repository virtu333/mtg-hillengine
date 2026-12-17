import { createStore, del, get, keys, set, type UseStore } from "idb-keyval";
import { useEffect } from "react";

import type { DecisionRecordingOptions, EngineWorkerClient } from "../../adapter/engine-worker-client.ts";
import { WasmAdapter } from "../../adapter/wasm-adapter.ts";
import { isTeamMode } from "../../config/teamMode.ts";
import { GOLDFISH_DIFFICULTY } from "../../constants/ai.ts";
import { loadActiveGame } from "../../services/gamePersistence.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { teamProfileName } from "../../stores/teamIdentity.ts";

/**
 * Decision logs of games against the bot, for training data (mtg-hillengine).
 *
 * The browser engine writes the log in the same format the game server writes for games between
 * teammates (engine-wasm `decision_recording`). This keeps its lines in IndexedDB as they are
 * written, so a reload loses nothing, and sends the finished log to the workspace
 * (POST /api/auth/bot-games) once the match is over. A log the workspace could not take stays here
 * and is sent again on a later visit. Goldfish games are not recorded.
 */

/** Where the bot-game workspace endpoint lives on the game domain. */
export const BOT_GAMES_URL = "/api/auth/bot-games";
/** Answers that mean the workspace will never take this log. */
const REFUSED_FOR_GOOD = new Set([400, 409, 413, 415, 422]);
/** Sends that failed on the server's side or the network's before a log is dropped. */
const MAX_SEND_TRIES = 8;
/** A log that never ended (the game was left or replaced) is dropped after this long. */
const UNFINISHED_TTL_MS = 7 * 24 * 60 * 60 * 1000;

interface LogMeta {
  game: string;
  /** Number of chunks stored; chunk keys are `${game}/${index}`. */
  chunks: number;
  ended: boolean;
  tries: number;
  updatedAt: number;
}

let store: UseStore | null = null;
function db(): UseStore {
  store ??= createStore("phase-bot-game-logs", "logs");
  return store;
}

const metaKey = (game: string) => `${game}/meta`;
const chunkKey = (game: string, index: number) => `${game}/${index}`;

/** Each log's work runs one step at a time, in order. */
let queue: Promise<unknown> = Promise.resolve();
function serial<T>(work: () => Promise<T>): Promise<T> {
  const next = queue.then(work, work);
  queue = next.catch(() => undefined);
  return next;
}

async function forget(meta: LogMeta): Promise<void> {
  for (let i = 0; i < meta.chunks; i++) await del(chunkKey(meta.game, i), db());
  await del(metaKey(meta.game), db());
}

async function gzip(text: string): Promise<{ body: BodyInit; type: string }> {
  if (typeof CompressionStream === "undefined") return { body: text, type: "application/x-ndjson" };
  const stream = new Blob([text]).stream().pipeThrough(new CompressionStream("gzip"));
  return { body: await new Response(stream).arrayBuffer(), type: "application/gzip" };
}

/** Send one ended log. Kept for a later try when the workspace or the network fails. */
async function send(meta: LogMeta): Promise<void> {
  const parts: string[] = [];
  for (let i = 0; i < meta.chunks; i++) parts.push((await get<string>(chunkKey(meta.game, i), db())) ?? "");
  const { body, type } = await gzip(parts.join(""));
  let status = 0;
  try {
    const response = await fetch(`${BOT_GAMES_URL}?game=${encodeURIComponent(meta.game)}`, {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": type },
      body,
    });
    status = response.status;
  } catch {
    status = 0;
  }
  // Taken, or refused for good: the log itself is bad or too big, and a retry won't change that.
  // Anything else (signed out, server down, offline) is tried again on a later visit.
  const settled = (status >= 200 && status < 300) || REFUSED_FOR_GOOD.has(status);
  if (settled || meta.tries + 1 >= MAX_SEND_TRIES) {
    await forget(meta);
    return;
  }
  await set(metaKey(meta.game), { ...meta, tries: meta.tries + 1, updatedAt: Date.now() }, db());
}

/**
 * Store the lines the engine wrote since the last take, and send the log once it has ended. When
 * the engine is not recording (the game was just installed, or reinstalled from a save), start it,
 * continuing the stored log if there is one.
 */
export function flushBotGameLog(
  client: Pick<EngineWorkerClient, "takeDecisionLines" | "startDecisionRecording">,
  game: string,
  options: Omit<DecisionRecordingOptions, "game" | "resumed">,
): Promise<void> {
  return serial(async () => {
    const taken = await client.takeDecisionLines();
    const { lines, ended, recording } = taken;
    if (!recording) {
      const meta = await get<LogMeta>(metaKey(game), db());
      // A log already sent is not started again (a reload of the game-over screen).
      if (!meta?.ended) await client.startDecisionRecording({ ...options, game, resumed: meta !== undefined });
      return;
    }
    // The lines belong to the game the engine is recording, which is this page's game unless the
    // page moved on to another game before the engine did.
    game = taken.game ?? game;
    const meta = await get<LogMeta>(metaKey(game), db());
    // Nothing stored and nothing new: this log was already sent, or nothing has happened yet.
    if (!meta && !lines) return;
    const next: LogMeta = meta ?? { game, chunks: 0, ended: false, tries: 0, updatedAt: Date.now() };
    if (lines) {
      await set(chunkKey(game, next.chunks), lines, db());
      next.chunks += 1;
    }
    next.ended ||= ended;
    next.updatedAt = Date.now();
    await set(metaKey(game), next, db());
    if (next.ended) await send(next);
  });
}

/** Send logs left from earlier visits; drop unfinished ones that are too old to end. */
export function sendPendingBotGameLogs(now = Date.now()): Promise<void> {
  return serial(async () => {
    const all = (await keys(db())).filter((key): key is string => typeof key === "string" && key.endsWith("/meta"));
    for (const key of all) {
      const meta = await get<LogMeta>(key, db());
      if (!meta) continue;
      if (meta.ended) await send(meta);
      else if (now - meta.updatedAt > UNFINISHED_TTL_MS) await forget(meta);
    }
  });
}

/** The engine client of a two-player game against the bot on a team site, or null. */
function botGameClient(gameId: string | undefined): { client: EngineWorkerClient; bot: string } | null {
  if (!gameId || !isTeamMode() || !teamProfileName()) return null;
  const meta = loadActiveGame();
  if (!meta || meta.id !== gameId || meta.mode !== "ai") return null;
  const seats = meta.aiSeats ?? [{ difficulty: meta.difficulty }];
  if (seats.length !== 1 || seats[0].difficulty === GOLDFISH_DIFFICULTY) return null;
  const { adapter, gameState } = useGameStore.getState();
  if (!(adapter instanceof WasmAdapter) || gameState?.players.length !== 2) return null;
  const client = adapter.getEngineClient();
  return client ? { client, bot: seats[0].difficulty } : null;
}

/**
 * Record this page's game against the bot, for the whole game: after every update, store the new
 * lines (starting the engine's recording when it isn't), and send the log when the match is over.
 */
export function useBotGameLog(gameId: string | undefined): void {
  const gameState = useGameStore((s) => s.gameState);

  useEffect(() => {
    void sendPendingBotGameLogs();
  }, []);

  useEffect(() => {
    if (!gameState || !gameId) return;
    const found = botGameClient(gameId);
    if (!found) return;
    void flushBotGameLog(found.client, gameId, {
      build: __BUILD_HASH__ || undefined,
      seats: [{ name: teamProfileName() ?? "Player" }, { name: "Bot", bot: found.bot }],
    }).catch(() => undefined);
  }, [gameId, gameState]);
}
