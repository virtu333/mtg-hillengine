/**
 * Team builds: the address each game was opened with, so going back to a game
 * opens it the same way. A resume built from the saved game alone would lose
 * the match's table help (?assist=), best-of and a joiner's ?mode=join.
 */
const KEY = "team-game-address";
const KEEP = 8;

type Saved = { id: string; search: string }[];

function read(): Saved {
  try {
    const value = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(value) ? value.filter((x) => typeof x?.id === "string" && typeof x?.search === "string") : [];
  } catch {
    return [];
  }
}

/** Remember how game `id` was opened (its query string, "?mode=..."). */
export function rememberGameAddress(id: string, search: string): void {
  if (!search.startsWith("?")) return;
  // A room password in the address isn't kept.
  const params = new URLSearchParams(search);
  params.delete("password");
  search = `?${params}`;
  try {
    const rest = read().filter((x) => x.id !== id);
    localStorage.setItem(KEY, JSON.stringify([{ id, search }, ...rest].slice(0, KEEP)));
  } catch {
    /* storage blocked */
  }
}

/** The game page address game `id` was opened with, if this browser remembers it. */
export function gameAddress(id: string): string | null {
  const saved = read().find((x) => x.id === id);
  return saved ? `/game/${id}${saved.search}` : null;
}
