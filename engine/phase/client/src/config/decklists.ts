import type { Decklists } from "../adapter/types.ts";

/**
 * Team play (mtg-hillengine fork, not upstream): open or closed decklists.
 * The host picks it in the workspace's Play sheet; the team start page turns
 * it into `?lists=open|closed` on the game URL and into the hosted match's
 * config, so the engine knows whether a sideboarding player may see the
 * other's game 1 lists. Team games are open unless the host chose closed.
 */
export function teamDecklists(lists: string | null | undefined): Decklists {
  return lists?.trim().toLowerCase() === "closed" ? "Closed" : "Open";
}

/** The game URL's `?lists=`: only `open` opens the lists; anything else, or nothing, is the engine's Closed. */
export function decklistsFromQuery(value: string | null | undefined): Decklists | undefined {
  return value?.trim().toLowerCase() === "open" ? "Open" : undefined;
}
