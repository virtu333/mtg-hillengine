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
/** Longer than any resumable game: the server keeps sessions for 2 days. */
const ARCHIVE_TTL_MS = 3 * 24 * 60 * 60 * 1000;
const WRITE_DELAY_MS = 200;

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

/** Every archived log, read once at startup and kept current by each write. */
const archived = new Map<string, readonly GameLogEntry[]>();
let loaded = false;
let loading: Promise<void> | null = null;
const pendingWrites = new Set<string>();
let writeTimer: ReturnType<typeof setTimeout> | null = null;

function isArchivedLog(value: unknown): value is ArchivedLog {
  return typeof value === "object" && value !== null
    && typeof (value as ArchivedLog).savedAt === "number"
    && Array.isArray((value as ArchivedLog).entries);
}

/**
 * Read the archive into memory, dropping logs older than any game that can
 * still be resumed. Resolves (never rejects) once the logs are readable.
 */
export function loadGameLogArchive(now = Date.now()): Promise<void> {
  loading ??= (async () => {
    try {
      const records: Array<[IDBValidKey, unknown]> = [];
      await withLogs("readonly", (logs) => {
        const cursor = logs.openCursor();
        cursor.onsuccess = () => {
          if (!cursor.result) return;
          records.push([cursor.result.key, cursor.result.value]);
          cursor.result.continue();
        };
      });
      const stale: IDBValidKey[] = [];
      for (const [key, record] of records) {
        if (typeof key !== "string" || !isArchivedLog(record) || now - record.savedAt > ARCHIVE_TTL_MS) {
          stale.push(key);
        } else if (!archived.has(key)) {
          archived.set(key, record.entries);
        }
      }
      if (stale.length) await withLogs("readwrite", (logs) => { for (const key of stale) logs.delete(key); });
    } catch { /* best effort: a game without its old log still plays */ }
    loaded = true;
  })();
  return loading;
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
  const savedAt = Date.now();
  try {
    await withLogs("readwrite", (logs) => {
      for (const gameId of writes) {
        const log = archived.get(gameId);
        if (log) logs.put({ savedAt, entries: [...log] } satisfies ArchivedLog, gameId);
      }
    });
  } catch { /* best effort: the game itself is unaffected */ }
}

/** Keep the whole current log of `gameId`; it is written shortly after. */
export function archiveGameLog(gameId: string, log: readonly GameLogEntry[]): void {
  archived.set(gameId, log.slice(-MAX_ARCHIVED_LOG_ENTRIES));
  pendingWrites.add(gameId);
  if (writeTimer === null) {
    writeTimer = setTimeout(() => { void flushGameLogArchive(); }, WRITE_DELAY_MS);
  }
}

/**
 * The archived log of `gameId`, oldest first; empty when there is none.
 * Synchronous once the archive is read, so a resume that already has it adds
 * no wait before installing the game.
 */
export async function loadGameLog(gameId: string): Promise<readonly GameLogEntry[]> {
  if (!loaded) await loadGameLogArchive();
  return archived.get(gameId) ?? [];
}

/** The archived log of `gameId` if the archive has been read. */
export function archivedGameLog(gameId: string): readonly GameLogEntry[] | undefined {
  return loaded ? archived.get(gameId) ?? [] : undefined;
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
  void loadGameLogArchive();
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
