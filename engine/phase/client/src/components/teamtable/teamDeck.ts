import { loadSavedDeck } from "../../constants/storage.ts";
import { getCachedFeed } from "../../services/feedPersistence.ts";
import { getDeckFeedOrigin } from "../../services/feedService.ts";
import { isTeamDecksFeed, teamDecksFeedId } from "../../config/teamMode.ts";

/**
 * Whether `deckName` is ready to play as the list the workspace picked. The
 * Play link names the deck version (`?version=`); the deck saved under that
 * name counts only once the team feed has brought that version, so an older
 * list cached from an earlier visit waits for the feed rather than launching.
 * A link without a version takes the saved deck as it is. `format` picks the
 * team feed the deck comes from (data/feedRegistry.ts: one per format).
 */
export function pickedDeckLoaded(deckName: string, version: string | null, format: string | null = null): boolean {
  if (loadSavedDeck(deckName) == null) return false;
  if (!version) return true;
  const feedId = teamDecksFeedId(format);
  if (getDeckFeedOrigin(deckName) !== feedId) return false;
  return feedEntryAt(deckName, version, format);
}

/**
 * Whether this browser's copy of the format's team feed has `deckName` at
 * `version` (no version: at any version).
 */
export function feedEntryAt(deckName: string, version: string | null, format: string | null = null): boolean {
  // The workspace's feed entries carry their version id; the client keeps it in the cached feed.
  const entry = getCachedFeed(teamDecksFeedId(format))?.decks.find((d) => d.name === deckName) as { versionId?: unknown } | undefined;
  if (!entry) return false;
  return !version || entry.versionId === version;
}

/**
 * Whether a deck saved under `deckName` isn't this format's team-feed copy.
 * The deck list shows a saved deck in place of a feed entry with its name, so
 * the team's list can't be dealt to the bot until it is renamed.
 */
export function botDeckNameTaken(deckName: string, format: string | null = null): boolean {
  return loadSavedDeck(deckName) != null && getDeckFeedOrigin(deckName) !== teamDecksFeedId(format);
}

/**
 * Whether the bot can be dealt `deckName` as the workspace picked it: this
 * browser's mirror of the format's team feed has it (at `version`, when the
 * link names one). A deck of the player's own under the same name never counts.
 */
export function botDeckLoaded(deckName: string, version: string | null, format: string | null = null): boolean {
  return loadSavedDeck(deckName) != null
    && getDeckFeedOrigin(deckName) === teamDecksFeedId(format)
    && (!version || feedEntryAt(deckName, version, format));
}

/**
 * Whether a deck saved under `deckName` didn't come from a team feed (the
 * player's own deck, or another feed's). The feed never replaces it, so the
 * team's list can't arrive under that name until it is renamed.
 */
export function deckNameTakenLocally(deckName: string): boolean {
  return loadSavedDeck(deckName) != null && !isTeamDecksFeed(getDeckFeedOrigin(deckName));
}
