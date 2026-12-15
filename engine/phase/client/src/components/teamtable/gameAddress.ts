/**
 * Team builds: the address each game was opened with, and the server game it
 * plays, so going back to a game opens it the same way and only with its own
 * seat. A resume built from the saved game alone would lose the match's table
 * help (?assist=), best-of and a joiner's ?mode=join; and this browser keeps
 * one seat token at a time, which may by now belong to a newer game.
 */
const KEY = "team-game-address";
const KEEP = 40;

type Entry = { id: string; search: string; code?: string };

function read(): Entry[] {
  try {
    const value = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(value)
      ? value.filter((x) => typeof x?.id === "string" && typeof x?.search === "string" && (x.code === undefined || typeof x.code === "string"))
      : [];
  } catch {
    return [];
  }
}

function write(id: string, change: (entry: Entry) => Entry): void {
  try {
    const all = read();
    const entry = change(all.find((x) => x.id === id) ?? { id, search: "" });
    localStorage.setItem(KEY, JSON.stringify([entry, ...all.filter((x) => x.id !== id)].slice(0, KEEP)));
  } catch {
    /* storage blocked */
  }
}

/** Remember how game `id` was opened (its query string, "?mode=..."). */
export function rememberGameAddress(id: string, search: string): void {
  if (!search.startsWith("?")) return;
  // A room password in the address isn't kept.
  const params = new URLSearchParams(search);
  params.delete("password");
  write(id, (entry) => ({ ...entry, search: `?${params}` }));
}

/** Remember the server game code game `id` holds a seat in. */
export function rememberGameCode(id: string, code: string): void {
  write(id, (entry) => ({ ...entry, code: code.toUpperCase() }));
}

/** The game page address game `id` was opened with, if this browser remembers it. */
export function gameAddress(id: string): string | null {
  const saved = read().find((x) => x.id === id);
  return saved?.search ? `/game/${id}${saved.search}` : null;
}

/** The server game code game `id` plays: the one its seat was saved with, else the code it was joined by. */
export function gameCodeOf(id: string): string | null {
  const saved = read().find((x) => x.id === id);
  if (!saved) return null;
  return saved.code ?? new URLSearchParams(saved.search).get("code")?.toUpperCase() ?? null;
}

/** The game page that holds a seat in server game `code`, if this browser remembers one. */
export function gameIdForCode(code: string): string | null {
  const upper = code.toUpperCase();
  return read().find((x) => gameCodeOf(x.id) === upper)?.id ?? null;
}

/**
 * Whether this browser's saved seat (for server game `sessionCode`) is game
 * `id`'s. A game this browser knows to be another server game is not; a game
 * it knows nothing about is taken to be, as before.
 */
export function seatBelongsTo(id: string, sessionCode: string): boolean {
  const code = gameCodeOf(id);
  return code === null || code === sessionCode.toUpperCase();
}
