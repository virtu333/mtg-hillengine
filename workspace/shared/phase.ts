import type { Deck } from './model.ts';

/**
 * The name a workspace deck has in the Phase game client's deck list, where the
 * team-decks feed (GET /api/phase/feed) puts every active Standard deck.
 * Two active decks with the same name get " 2", " 3" in the feed; links use the
 * plain name, which picks the first.
 */
export function phaseDeckName(deck: Pick<Deck, 'name' | 'kind'>, variant?: string): string {
  return `${deck.name}${variant ? ` · ${variant}` : ''} (${deck.kind === 'gauntlet' ? 'gauntlet' : 'team'})`;
}

/** Whether the game client lists this deck: the feed carries active Standard decks with a list. */
export function playableInPhase(deck: Pick<Deck, 'format' | 'archived'>, hasList: boolean): boolean {
  return deck.format === 'standard' && !deck.archived && hasList;
}

/** The game client's match setup with this deck already picked (team build reads ?deck=). */
export function phaseSetupUrl(gameUrl: string, deck: Pick<Deck, 'name' | 'kind'> | string): string {
  return `${gameUrl.replace(/\/+$/, '')}/setup?${new URLSearchParams({ deck: typeof deck === 'string' ? deck : phaseDeckName(deck) })}`;
}
