import type { AssistMode, Deck } from './model.ts';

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

/** Phase's names for the formats the workspace knows (engine GameFormat). */
export const PHASE_FORMATS: Record<string, string> = { standard: 'Standard', pioneer: 'Pioneer', modern: 'Modern', limited: 'Limited' };

/**
 * The game client's match setup with this deck already picked (team build reads ?deck=).
 * `format` (Phase's own ?format= name) and `version` say which registration the link is for,
 * so two decks with the same name in two formats never share a link.
 */
export function phaseSetupUrl(gameUrl: string, deck: Pick<Deck, 'name' | 'kind'> | string, bind?: { format: string; versionId?: string }): string {
  const q = new URLSearchParams({ deck: typeof deck === 'string' ? deck : phaseDeckName(deck) });
  if (bind) q.set('format', PHASE_FORMATS[bind.format] ?? bind.format);
  if (bind?.versionId) q.set('version', bind.versionId);
  return `${gameUrl.replace(/\/+$/, '')}/setup?${q}`;
}

/** Who the player picked to play in the workspace's Play sheet. */
export type PlayOpponent = 'teammate' | 'bot' | 'goldfish';
export type PlayMatch = 'bo1' | 'bo3';
/** How much a bot opponent reads the player's hand (the game client's `?read=`). */
export type PlayRead = 'counts' | 'standard' | 'full' | 'perfect';
export const PLAY_READS: readonly PlayRead[] = ['counts', 'standard', 'full', 'perfect'];
/** Whether a bot opponent knows the player's list (`open`) or only that it is one of the team's decks (`closed`; the game client's `?lists=`). */
export type PlayLists = 'open' | 'closed';

/**
 * The game client's team start page: the deck, best-of and opponent are chosen in the
 * workspace, so it goes straight into a game (bot) or joins or opens one (teammate).
 */
export function phaseStartUrl(
  gameUrl: string,
  deck: Pick<Deck, 'name' | 'kind'> | string,
  pick: { format: string; versionId?: string; opponent: PlayOpponent; match: PlayMatch; assist?: AssistMode; read?: PlayRead; lists?: PlayLists },
): string {
  const q = new URLSearchParams({ deck: typeof deck === 'string' ? deck : phaseDeckName(deck) });
  q.set('format', PHASE_FORMATS[pick.format] ?? pick.format);
  if (pick.versionId) q.set('version', pick.versionId);
  q.set('vs', pick.opponent);
  q.set('match', pick.match);
  // Practice is the game client's default, so only the other modes are spelled out.
  if (pick.assist && pick.assist !== 'practice') q.set('assist', pick.assist);
  if (pick.opponent === 'bot' && pick.read) q.set('read', pick.read);
  if (pick.opponent === 'bot' && pick.lists === 'closed') q.set('lists', 'closed');
  return `${gameUrl.replace(/\/+$/, '')}/start?${q}`;
}
