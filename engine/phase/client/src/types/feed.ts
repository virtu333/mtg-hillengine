import type { CommanderEntry, DeckEntry } from "../services/deckParser";

export interface FeedDeck {
  name: string;
  author?: string;
  description?: string;
  colors: string[];
  tags?: string[];
  main: DeckEntry[];
  sideboard: DeckEntry[];
  commander?: CommanderEntry[] | null;
  companion?: string;
}

export interface Feed {
  id: string;
  name: string;
  description?: string;
  icon?: string;
  format?: string;
  version: number;
  updated: string;
  source?: string;
  decks: FeedDeck[];
}

export interface FeedSource {
  id: string;
  name: string;
  description?: string;
  icon?: string;
  format?: string;
  type: "bundled" | "remote";
  url: string;
  /** An empty deck list is valid and clears the feed's decks, instead of
   *  being refused as a broken catalog. For feeds a team curates. */
  mayBeEmpty?: boolean;
  /** Data provider credited with a link wherever the feed is listed. */
  attribution?: { name: string; url: string };
}

export interface FeedSubscription {
  sourceId: string;
  url: string;
  type: "bundled" | "remote";
  subscribedAt: number;
  lastRefreshedAt: number;
  lastVersion: number;
  error?: string;
}
