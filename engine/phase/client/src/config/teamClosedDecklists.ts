import type { ClosedDecklist } from "../adapter/aiHandReading";
import { getCachedFeed } from "../services/feedPersistence";
import { TEAM_DECKS_FEED_ID } from "./teamMode";

/**
 * Team build: under closed decklists the bot assumes its opponent is on one of
 * the team's decks (ours and the gauntlet), each equally likely, without
 * knowing which.
 */
export function teamClosedDecklists(): ClosedDecklist[] {
  const feed = getCachedFeed(TEAM_DECKS_FEED_ID);
  return (feed?.decks ?? [])
    .filter((deck) => deck.main.length > 0)
    .map((deck) => ({
      name: deck.name,
      main: deck.main.flatMap((entry) => Array.from({ length: entry.count }, () => entry.name)),
    }));
}
