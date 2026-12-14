import { isTeamMode } from "./teamMode";

/**
 * The team table (mtg-hillengine fork, not upstream): a second game board,
 * built for the team's Standard matches, drawn by `components/teamtable/`.
 * It reuses Phase's engine, adapters, stores and rare-prompt dialogs; only the
 * board, hand, stack and action controls are its own.
 *
 * Team builds only. A player turns it on or off from the table's menu, or with
 * `?table=new` / `?table=phase` on the game URL; the choice is remembered.
 */
const STORAGE_KEY = "phase-team-table";
const QUERY_PARAM = "table";

type Choice = "new" | "phase";

function storedChoice(): Choice | null {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return value === "new" || value === "phase" ? value : null;
  } catch {
    return null;
  }
}

/** Default when the player hasn't chosen. Flip to "new" once team play shows no hangs. */
const DEFAULT_CHOICE: Choice = "phase";

/** Reads (and remembers) `?table=` from the current URL. */
export function applyTableQueryParam(): void {
  if (typeof window === "undefined" || !isTeamMode()) return;
  const url = new URL(window.location.href);
  const value = url.searchParams.get(QUERY_PARAM);
  if (value !== "new" && value !== "phase") return;
  setTeamTableChoice(value);
  url.searchParams.delete(QUERY_PARAM);
  window.history.replaceState(window.history.state, "", `${url.pathname}${url.search}${url.hash}`);
}

export function setTeamTableChoice(choice: Choice): void {
  try {
    localStorage.setItem(STORAGE_KEY, choice);
  } catch {
    // Private mode: the choice lasts for this page only.
  }
  listeners.forEach((listener) => listener());
}

export function isTeamTableEnabled(): boolean {
  if (!isTeamMode()) return false;
  return (storedChoice() ?? DEFAULT_CHOICE) === "new";
}

const listeners = new Set<() => void>();

/** For useSyncExternalStore. */
export function subscribeTeamTable(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/**
 * Prompts the team table draws itself. Phase's dialog for these stays hidden
 * while the table is on; every other prompt keeps Phase's dialog.
 */
const TABLE_PROMPTS: ReadonlySet<string> = new Set(["ScryChoice", "SurveilChoice"]);

export function tableOwnsPrompt(waitingForType: string | undefined): boolean {
  return waitingForType != null && TABLE_PROMPTS.has(waitingForType) && isTeamTableEnabled();
}
