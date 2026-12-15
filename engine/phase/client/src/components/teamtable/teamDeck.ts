import { loadSavedDeck } from "../../constants/storage.ts";
import { getCachedFeed } from "../../services/feedPersistence.ts";
import { getDeckFeedOrigin } from "../../services/feedService.ts";

/** The team workspace's Standard feed (data/feedRegistry.ts). */
const TEAM_FEED_ID = "team-decks";

/**
 * Whether `deckName` is ready to play as the list the workspace picked. The
 * Play link names the deck version (`?version=`); the deck saved under that
 * name counts only once the team feed has brought that version, so an older
 * list cached from an earlier visit waits for the feed rather than launching.
 * A link without a version takes the saved deck as it is.
 */
export function pickedDeckLoaded(deckName: string, version: string | null): boolean {
  if (loadSavedDeck(deckName) == null) return false;
  if (!version) return true;
  if (getDeckFeedOrigin(deckName) !== TEAM_FEED_ID) return false;
  // The workspace's feed entries carry their version id; the client keeps it in the cached feed.
  const entry = getCachedFeed(TEAM_FEED_ID)?.decks.find((d) => d.name === deckName) as { versionId?: unknown } | undefined;
  return entry?.versionId === version;
}

/**
 * Whether a deck saved under `deckName` didn't come from the team feed (the
 * player's own deck, or another feed's). The feed never replaces it, so the
 * team's list can't arrive under that name until it is renamed.
 */
export function deckNameTakenLocally(deckName: string): boolean {
  return loadSavedDeck(deckName) != null && getDeckFeedOrigin(deckName) !== TEAM_FEED_ID;
}
