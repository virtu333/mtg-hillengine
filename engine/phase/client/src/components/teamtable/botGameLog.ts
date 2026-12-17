import { createStore, del, get, keys, set, type UseStore } from "idb-keyval";
import { useEffect } from "react";
import { useLocation, useSearchParams } from "react-router";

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
 * (POST /api/auth/bot-games) once the match is over. Each log belongs to the profile that played
 * it: only that profile's visits send it. A log the workspace could not take stays here and is
 * sent again on a later visit. Goldfish games are not recorded.
 */

/** Where the bot-game workspace endpoint lives on the game domain. */
export const BOT_GAMES_URL = "/api/auth/bot-games";
/** Answers that mean the workspace will never take this log. */
const REFUSED_FOR_GOOD = new Set([400, 409, 413, 415, 422]);
/** Sends that failed on the server's side or the network's before a log is dropped. */
const MAX_SEND_TRIES = 8;
/** How long one send may take before it counts as failed. */
export const SEND_TIMEOUT_MS = 60_000;
/** A log that never ended (the game was left or replaced) is dropped after this long; so is the mark of a sent one. */
const KEEP_MS = 7 * 24 * 60 * 60 * 1000;

interface LogMeta {
  game: string;
  /** The profile that played the game; only its visits send the log. */
  owner: string;
  /** Number of chunks stored; chunk keys are `${game}/${index}`. */
  chunks: number;
  ended: boolean;
  /** The game was edited by hand (debug tools) at some point. */
  edited?: boolean;
  /** The workspace has the log; only this mark is kept, so the game is not recorded again. */
  sent?: boolean;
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

/**
 * Each game's stored log changes one step at a time, in order. Steps never wait on the network,
 * so a slow send holds up nothing.
 */
const chains = new Map<string, Promise<unknown>>();
function serial<T>(game: string, work: () => Promise<T>): Promise<T> {
  const next = (chains.get(game) ?? Promise.resolve()).then(work, work);
  const settled = next.catch(() => undefined);
  chains.set(game, settled);
  void settled.then(() => {
    if (chains.get(game) === settled) chains.delete(game);
  });
  return next;
}

async function dropChunks(meta: LogMeta): Promise<void> {
  for (let i = 0; i < meta.chunks; i++) await del(chunkKey(meta.game, i), db());
}

async function forget(meta: LogMeta): Promise<void> {
  await dropChunks(meta);
  await del(metaKey(meta.game), db());
}

async function gzip(text: string): Promise<{ body: BodyInit; type: string }> {
  if (typeof CompressionStream === "undefined") return { body: text, type: "application/x-ndjson" };
  const stream = new Blob([text]).stream().pipeThrough(new CompressionStream("gzip"));
  return { body: await new Response(stream).arrayBuffer(), type: "application/gzip" };
}

/** Logs being sent from this page, so one log is never sent twice at once. */
const sending = new Set<string>();

/**
 * Send one ended log, in the background. Kept for a later try when the workspace or the network
 * fails or takes too long; once taken, only a mark that it was sent is kept.
 */
async function send(game: string): Promise<void> {
  if (sending.has(game)) return;
  sending.add(game);
  try {
    const meta = await get<LogMeta>(metaKey(game), db());
    if (!meta?.ended || meta.sent) return;
    const parts: string[] = [];
    for (let i = 0; i < meta.chunks; i++) parts.push((await get<string>(chunkKey(game, i), db())) ?? "");
    const { body, type } = await gzip(parts.join(""));
    let status = 0;
    try {
      const response = await fetch(`${BOT_GAMES_URL}?game=${encodeURIComponent(game)}`, {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": type },
        body,
        signal: AbortSignal.timeout(SEND_TIMEOUT_MS),
      });
      status = response.status;
    } catch {
      status = 0;
    }
    await serial(game, async () => {
      const now = await get<LogMeta>(metaKey(game), db());
      if (!now) return;
      if (status >= 200 && status < 300) {
        await dropChunks(now);
        await set(metaKey(game), { ...now, chunks: 0, sent: true, updatedAt: Date.now() }, db());
      } else if (REFUSED_FOR_GOOD.has(status) || now.tries + 1 >= MAX_SEND_TRIES) {
        // Refused for good: the log itself is bad or too big, and a retry won't change that.
        await forget(now);
      } else {
        // Signed out, server down, offline, too slow: tried again on a later visit.
        await set(metaKey(game), { ...now, tries: now.tries + 1, updatedAt: Date.now() }, db());
      }
    });
  } finally {
    sending.delete(game);
  }
}

export interface BotGameLogOptions extends Omit<DecisionRecordingOptions, "game" | "resumed" | "edited"> {
  /** The signed-in profile playing this game. */
  owner: string;
}

/**
 * Store the lines the engine wrote since the last take, and send the log once it has ended. When
 * the engine is not recording (the game was just installed, or reinstalled from a save), start it,
 * continuing the stored log if there is one. Resolves once the lines are stored; the send goes on
 * in the background.
 */
export function flushBotGameLog(
  client: Pick<EngineWorkerClient, "takeDecisionLines" | "startDecisionRecording">,
  game: string,
  { owner, ...options }: BotGameLogOptions,
): Promise<void> {
  return serial(game, async () => {
    const taken = await client.takeDecisionLines();
    const { lines, ended, recording } = taken;
    if (!recording) {
      const meta = await get<LogMeta>(metaKey(game), db());
      // A finished log (sent or waiting to be) is not started again, as on a reload of the
      // game-over screen; nor is another profile's.
      if (meta && (meta.ended || meta.owner !== owner)) return;
      await client.startDecisionRecording({ ...options, game, resumed: meta !== undefined, edited: meta?.edited ?? false });
      return;
    }
    // The lines belong to the game the engine is recording, which is this page's game unless the
    // page moved on to another game before the engine did.
    const recorded = taken.game ?? game;
    const meta = await get<LogMeta>(metaKey(recorded), db());
    if (meta?.sent) return;
    // Nothing stored and nothing new: nothing has happened yet.
    if (!meta && !lines) return;
    const next: LogMeta = meta ?? { game: recorded, owner, chunks: 0, ended: false, tries: 0, updatedAt: Date.now() };
    if (lines) {
      await set(chunkKey(recorded, next.chunks), lines, db());
      next.chunks += 1;
    }
    next.ended ||= ended;
    next.edited = (next.edited ?? false) || taken.edited;
    next.updatedAt = Date.now();
    await set(metaKey(recorded), next, db());
    if (next.ended) void send(recorded);
  });
}

/**
 * Send this profile's logs left from earlier visits; drop unfinished ones too old to end, and old
 * marks of sent ones. Other profiles' logs wait for their own visits.
 */
export async function sendPendingBotGameLogs(owner: string, now = Date.now()): Promise<void> {
  const all = (await keys(db())).filter((key): key is string => typeof key === "string" && key.endsWith("/meta"));
  for (const key of all) {
    const meta = await get<LogMeta>(key, db());
    if (!meta) continue;
    const stale = now - meta.updatedAt > KEEP_MS;
    if (meta.sent || !meta.ended) {
      if (stale) await serial(meta.game, () => forget(meta));
    } else if (meta.owner === owner) {
      await send(meta.game);
    }
  }
}

/** What this page's game was launched as: its address says so, and survives a reload. */
interface BotLaunch {
  bot: string;
}

/**
 * The bot seat of this page's game, from the game's own address (and the seats it was launched
 * with), not from the saved active game: every tab shares that, and another tab's game replaces it.
 */
export function launchedBot(gameId: string, search: URLSearchParams, state: unknown): BotLaunch | null {
  if (search.get("mode") !== "ai" || (search.get("players") ?? "2") !== "2") return null;
  const launched = (state as { aiSeats?: { difficulty: string }[] } | null)?.aiSeats;
  const saved = loadActiveGame();
  const seats = launched ?? (saved?.id === gameId && saved.mode === "ai" ? saved.aiSeats : undefined);
  if (seats && seats.length !== 1) return null;
  const bot = seats?.[0]?.difficulty ?? search.get("difficulty");
  if (!bot || bot === GOLDFISH_DIFFICULTY) return null;
  return { bot };
}

/** The engine client of this page's two-player game, or null. */
function engineClient(): EngineWorkerClient | null {
  const { adapter, gameState } = useGameStore.getState();
  if (!(adapter instanceof WasmAdapter) || gameState?.players.length !== 2) return null;
  return adapter.getEngineClient() ?? null;
}

/**
 * Record this page's game against the bot, for the whole game: after every update, store the new
 * lines (starting the engine's recording when it isn't), and send the log when the match is over.
 */
export function useBotGameLog(gameId: string | undefined): void {
  const gameState = useGameStore((s) => s.gameState);
  const [search] = useSearchParams();
  const location = useLocation();
  const owner = isTeamMode() ? teamProfileName() : null;

  useEffect(() => {
    if (owner) void sendPendingBotGameLogs(owner).catch(() => undefined);
  }, [owner]);

  useEffect(() => {
    if (!gameState || !gameId || !owner) return;
    const launch = launchedBot(gameId, search, location.state);
    const client = launch && engineClient();
    if (!launch || !client) return;
    void flushBotGameLog(client, gameId, {
      owner,
      build: __BUILD_HASH__ || undefined,
      seats: [{ name: owner }, { name: "Bot", bot: launch.bot }],
    }).catch(() => undefined);
  }, [gameId, gameState, owner, search, location.state]);
}
