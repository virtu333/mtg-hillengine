import type { GameLogEntry } from "../adapter/types";

/**
 * Keeps each game's log in IndexedDB so leaving a game and coming back shows
 * the log from the start (mtg-hillengine fork).
 *
 * The log is presentation history the client builds from per-action
 * `log_entries`; neither a saved local game nor a server's reconnect
 * `GameStarted` carries it. Without this archive a resumed bot game or a
 * rejoined teammate game starts with an empty log.
 *
 * Writes are coalesced per game and always store the whole current log, so a
 * takeback that trims the log, or a fresh start that reuses a game id, simply
 * overwrites the record.
 */

/** Same cap as the store's `logHistory`. */
export const MAX_ARCHIVED_LOG_ENTRIES = 2000;
/**
 * Server games are kept 2 days, but a saved bot game has no expiry; a month
 * covers any game a player is likely to come back to.
 */
const ARCHIVE_TTL_MS = 30 * 24 * 60 * 60 * 1000;
/** Coalesces a burst of entries (one action's batch) into one write. */
const WRITE_DELAY_MS = 50;

interface ArchivedLog {
  savedAt: number;
  entries: GameLogEntry[];
}

/*
 * Plain IndexedDB rather than idb-keyval: the archive is its own database,
 * and tests that script the game saves' idb-keyval calls one by one must not
 * see its writes.
 */
let database: Promise<IDBDatabase> | null = null;
function openArchive(): Promise<IDBDatabase> {
  database ??= new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open("phase-game-log", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("logs");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  return database;
}

/** Run `use` in one transaction on the logs store; resolves when it commits. */
async function withLogs<T>(mode: IDBTransactionMode, use: (logs: IDBObjectStore) => T): Promise<T> {
  const db = await openArchive();
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction("logs", mode);
    const value = use(tx.objectStore("logs"));
    tx.oncomplete = () => resolve(value);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

/** This page's logs, kept current by each change and written shortly after it. */
const archived = new Map<string, ArchivedLog>();
const pendingWrites = new Set<string>();
let writeTimer: ReturnType<typeof setTimeout> | null = null;

function isArchivedLog(value: unknown): value is ArchivedLog {
  return typeof value === "object" && value !== null
    && typeof (value as ArchivedLog).savedAt === "number"
    && Array.isArray((value as ArchivedLog).entries);
}

/** Drop logs older than any game a player is likely to resume. */
export async function pruneGameLogArchive(now = Date.now()): Promise<void> {
  try {
    await withLogs("readwrite", (logs) => {
      const cursor = logs.openCursor();
      cursor.onsuccess = () => {
        const at = cursor.result;
        if (!at) return;
        if (!isArchivedLog(at.value) || now - at.value.savedAt > ARCHIVE_TTL_MS) at.delete();
        at.continue();
      };
    });
  } catch { /* best effort */ }
}

/** Write every queued log now. */
export async function flushGameLogArchive(): Promise<void> {
  if (writeTimer !== null) {
    clearTimeout(writeTimer);
    writeTimer = null;
  }
  const writes = [...pendingWrites];
  pendingWrites.clear();
  if (!writes.length) return;
  try {
    await withLogs("readwrite", (logs) => {
      for (const gameId of writes) {
        const record = archived.get(gameId);
        if (record) logs.put(record, gameId);
      }
    });
  } catch { /* best effort: the game itself is unaffected */ }
}

/** Keep the whole current log of `gameId`; it is written shortly after. */
export function archiveGameLog(gameId: string, log: readonly GameLogEntry[]): void {
  archived.set(gameId, { savedAt: Date.now(), entries: log.slice(-MAX_ARCHIVED_LOG_ENTRIES) });
  pendingWrites.add(gameId);
  if (writeTimer === null) {
    writeTimer = setTimeout(() => { void flushGameLogArchive(); }, WRITE_DELAY_MS);
  }
}

/**
 * The log of `gameId`, oldest first; empty when there is none. Read from the
 * database each time, since another tab may have played the game since this
 * page last saw it; this page's own copy wins only when it is newer.
 */
export async function loadGameLog(gameId: string): Promise<readonly GameLogEntry[]> {
  const mine = archived.get(gameId);
  let stored: ArchivedLog | undefined;
  try {
    const request = await withLogs("readonly", (logs) => logs.get(gameId));
    const value: unknown = request.result;
    if (isArchivedLog(value)) stored = value;
  } catch { /* no database: this page's copy is all there is */ }
  const newest = mine && (!stored || mine.savedAt >= stored.savedAt) ? mine : stored;
  if (!newest || Date.now() - newest.savedAt > ARCHIVE_TTL_MS) return [];
  return newest.entries;
}

/** This page's copy of the log of `gameId`, for an in-page engine recovery. */
export function pageGameLog(gameId: string | null): readonly GameLogEntry[] {
  return (gameId && archived.get(gameId)?.entries) || [];
}

/**
 * The store fields for a log that continues an archived one: the archive
 * first, then entries logged since the game was installed, renumbered so
 * `seq` stays unique and increasing.
 */
export function continueGameLog(
  archived: readonly GameLogEntry[],
  since: readonly GameLogEntry[] = [],
): { logHistory: GameLogEntry[]; nextLogSeq: number } {
  const logHistory = [...archived, ...since]
    .slice(-MAX_ARCHIVED_LOG_ENTRIES)
    .map((entry, seq) => ({ ...entry, seq }));
  return { logHistory, nextLogSeq: logHistory.length };
}

interface LogSource {
  gameId: string | null;
  logHistory: GameLogEntry[];
}

/**
 * Archive the log whenever it changes for a known game. Returns the
 * unsubscribe function. Leaving a game resets the store with no game id, so
 * the reset never overwrites the archive.
 */
export function startGameLogArchive(
  subscribe: (listener: (state: LogSource, prev: LogSource) => void) => () => void,
): () => void {
  void pruneGameLogArchive();
  const unsubscribe = subscribe((state, prev) => {
    if (state.gameId && state.logHistory !== prev.logHistory) {
      archiveGameLog(state.gameId, state.logHistory);
    }
  });
  const flushWhenHidden = () => {
    if (document.visibilityState === "hidden") void flushGameLogArchive();
  };
  const flushNow = () => { void flushGameLogArchive(); };
  if (typeof window !== "undefined") {
    window.addEventListener("pagehide", flushNow);
    document.addEventListener("visibilitychange", flushWhenHidden);
  }
  return () => {
    unsubscribe();
    if (typeof window !== "undefined") {
      window.removeEventListener("pagehide", flushNow);
      document.removeEventListener("visibilitychange", flushWhenHidden);
    }
  };
}
