import type { WaitingFor } from "../adapter/types.ts";
import { promptOwner } from "./promptOwner.ts";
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

/** The choice made on this page. It wins over storage, which may have refused it (private mode, a full quota). */
let pageChoice: Choice | null = null;

function storedChoice(): Choice | null {
  if (pageChoice) return pageChoice;
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return value === "new" || value === "phase" ? value : null;
  } catch {
    return null;
  }
}

/** Default when the player hasn't chosen: the team table. Phase's board stays one click away in the ⋯ menu. */
const DEFAULT_CHOICE: Choice = "new";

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
  pageChoice = choice;
  try {
    localStorage.setItem(STORAGE_KEY, choice);
  } catch {
    // Private mode: the choice lasts for this page only (`pageChoice`).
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
 * Prompts the team table draws itself (see `promptOwner.ts`). Phase's dialog
 * for these stays hidden while the table is on; every other prompt keeps
 * Phase's dialog.
 */
export function tableOwnsPrompt(waitingFor: WaitingFor | null | undefined): boolean {
  if (waitingFor == null || !isTeamTableEnabled()) return false;
  return promptOwner(waitingFor) === "table";
}
