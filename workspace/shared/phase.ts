import type { AssistMode, Deck } from './model.ts';

/** Phase's names for the formats the workspace knows (engine GameFormat). */
export const PHASE_FORMATS: Record<string, string> = { standard: 'Standard', pioneer: 'Pioneer', modern: 'Modern', limited: 'Limited' };

/** Formats the game client can play. Standard always; the others once an admin turns them on (settings `playFormats`). */
export const PLAYABLE_FORMATS = ['standard', 'pioneer', 'modern'] as const;

/**
 * The name a workspace deck has in the Phase game client's deck list, where each format's
 * team feed (GET /api/phase/feed?format=) puts every active deck of that format.
 * The client keeps saved decks of every format under one set of names, so decks outside
 * Standard carry their format ("Izzet Prowess (Modern gauntlet)") and never take the name of
 * a Standard deck. Two active decks with the same name get " 2", " 3" in the feed; links use
 * the plain name, which picks the first.
 */
export function phaseDeckName(deck: Pick<Deck, 'name' | 'kind'> & { format?: string }, variant?: string): string {
  const kind = deck.kind === 'gauntlet' ? 'gauntlet' : 'team';
  const fmt = deck.format && deck.format !== 'standard' ? `${PHASE_FORMATS[deck.format] ?? deck.format} ` : '';
  return `${deck.name}${variant ? ` · ${variant}` : ''} (${fmt}${kind})`;
}

/** Whether the game client lists this deck: the feed carries active decks with a list, in the formats turned on. */
export function playableInPhase(deck: Pick<Deck, 'format' | 'archived'>, hasList: boolean, formats: readonly string[] = ['standard']): boolean {
  return formats.includes(deck.format) && !deck.archived && hasList;
}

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
/** How a bot opponent plays (the game client's `?style=`): as strong as it can with only the information a player has (the default), or like a typical tournament player. */
export type PlayStyle = 'strongest' | 'typical';
export const PLAY_STYLES: readonly PlayStyle[] = ['strongest', 'typical'];
/**
 * Open or closed decklists (the game client's `?lists=`). Against a bot: whether it knows the player's
 * list or only that it is one of the team's decks. In a teammate game the host picks it: under open lists
 * each player sees the other's game 1 list while sideboarding. Open is the game client's default.
 */
export type PlayLists = 'open' | 'closed';

/** A lobby game's code: what the game server's requested codes accept (six of A-Z and 0-9). */
export const LOBBY_CODE = /^[A-Z0-9]{6}$/;

/**
 * The game client's team start page: the deck, best-of and opponent are chosen in the
 * workspace, so it goes straight into a game (bot), opens the lobby game `host` names under its
 * code and waits, or joins the lobby game with code `join`.
 */
export function phaseStartUrl(
  gameUrl: string,
  deck: Pick<Deck, 'name' | 'kind'> | string,
  pick: {
    format: string; versionId?: string; opponent: PlayOpponent; match: PlayMatch; assist?: AssistMode; style?: PlayStyle; read?: PlayRead; lists?: PlayLists;
    /** The bot's deck, by its name in the game client's deck list. Unset: a random deck. */
    bot?: string;
    /** The bot deck's version id: the game client waits for that version of it. */
    botVersion?: string;
    host?: { lobbyId: string; code: string }; join?: string; claim?: string;
  },
): string {
  const q = new URLSearchParams({ deck: typeof deck === 'string' ? deck : phaseDeckName(deck) });
  q.set('format', PHASE_FORMATS[pick.format] ?? pick.format);
  if (pick.versionId) q.set('version', pick.versionId);
  q.set('vs', pick.opponent);
  q.set('match', pick.match);
  // Practice is the game client's default, so only the other modes are spelled out.
  if (pick.assist && pick.assist !== 'practice') q.set('assist', pick.assist);
  if (pick.opponent === 'bot' && pick.style === 'typical') q.set('style', 'typical');
  if (pick.opponent === 'bot' && pick.read) q.set('read', pick.read);
  if ((pick.opponent === 'bot' || (pick.opponent === 'teammate' && pick.host)) && pick.lists === 'closed') q.set('lists', 'closed');
  if (pick.opponent === 'bot' && pick.bot) q.set('bot', pick.bot);
  if (pick.opponent === 'bot' && pick.bot && pick.botVersion) q.set('botVersion', pick.botVersion);
  if (pick.opponent === 'teammate' && pick.host) { q.set('lobby', pick.host.lobbyId); q.set('code', pick.host.code); }
  if (pick.opponent === 'teammate' && pick.join) q.set('join', pick.join);
  // The joiner's claim on the seat: the game page names it when it gives the seat up.
  if (pick.opponent === 'teammate' && pick.join && pick.claim) q.set('claim', pick.claim);
  return `${gameUrl.replace(/\/+$/, '')}/start?${q}`;
}
