import type { GameFormat } from "../adapter/types";
import { ACTIVE_DECK_KEY } from "../constants/storage";
import { runtimeConfigValue } from "./runtimeConfig";

/**
 * Team build switch (mtg-hillengine fork, not upstream).
 *
 * A team deployment sets `teamMode: "1"` in its `/config.js` (PHASE_TEAM_MODE=1
 * on the phase-web image) to get a client trimmed for a Standard testing team:
 * Standard only, best-of-three by default, the team's decks instead of feeds
 * and precons, and no Commander, draft, feed, bracket, report or social chrome.
 * Rules UI (stack, targeting, scry/surveil, stops) is untouched.
 *
 * Everything gated here is hidden, not deleted, so upstream subtree pulls keep
 * merging cleanly and the default build behaves exactly like upstream.
 */
export function isTeamMode(): boolean {
  return runtimeConfigValue("teamMode", (value) => value === "1" || value === "true") !== null;
}

/** The one format a team deployment plays. */
export const TEAM_FORMAT: GameFormat = "Standard";

/** Feed id of the team's own decks (see data/feedRegistry.ts). */
export const TEAM_DECKS_FEED_ID = "team-decks";

/** Query parameter that picks the active deck on arrival, e.g. `/setup?deck=Dimir%20Midrange%20(team)`. */
export const DECK_QUERY_PARAM = "deck";

/**
 * Team build: a link like `/setup?deck=<name>` (the workspace's Play button)
 * makes `<name>` the active deck, then drops the parameter from the address so
 * a reload keeps whatever the player picks next. Runs once, before any page
 * reads the active deck. The deck may still be loading from the team feed; the
 * deck pickers select it by name once it arrives.
 */
export function applyDeckQueryParam(): void {
  if (typeof window === "undefined" || !isTeamMode()) return;
  const url = new URL(window.location.href);
  const deck = url.searchParams.get(DECK_QUERY_PARAM)?.trim();
  if (!deck) return;
  localStorage.setItem(ACTIVE_DECK_KEY, deck);
  url.searchParams.delete(DECK_QUERY_PARAM);
  window.history.replaceState(window.history.state, "", `${url.pathname}${url.search}${url.hash}`);
}
