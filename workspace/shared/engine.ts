/**
 * The boundary between the workspace and whichever rules engine the team adopts.
 *
 * An engine never writes workspace records directly. After each game (or match) it sends a
 * GameRecord to POST /api/ingest/match. The workspace matches decklists to registered deck
 * versions by hash, attaches the match to a session, and keeps the engine's own record id
 * so a replay link can be built later.
 *
 * The bake-off decides which engine this is (phase-rs first, XMage as fallback). Each one gets a
 * small adapter that turns its native game log into this shape. See docs/engine-adapter.md.
 */
import type { DeckLists } from './decklist.ts';
import { ASSIST_MODES, type AssistMode, type SessionMode } from './model.ts';
import { FORMATS } from './legality.ts';

export interface EngineInfo {
  /** e.g. "phase-rs", "xmage", "forge". */
  name: string;
  version: string;
}

export interface SeatRecord {
  /** Player display name; matched to the roster by name. */
  player: string;
  /** Either the parsed lists or the decklist text as exported (Arena/MTGO). */
  deck: DeckLists | string;
  /** Optional: the workspace deck version id, if the client launched the game from the workspace. */
  deckVersionId?: string;
}

export interface GameRecordGame {
  number: number;
  /** Seat index (0 or 1) that was on the play. */
  onPlay: 0 | 1;
  /** Seat index of the winner, or null for a draw. */
  winner: 0 | 1 | null;
  turns?: number;
  seed?: string;
  /** Free-text reason, e.g. "concede", "life", "decking". */
  endReason?: string;
}

export interface GameRecord {
  engine: EngineInfo;
  /** The engine's id for this match, used to dedupe and to link replays. */
  recordId: string;
  /**
   * The format the game was played in, as the workspace names it ("standard", "modern").
   * The match is filed in this format only: both seats' lists are looked up among decks of
   * this format, and an unknown list becomes a gauntlet deck of this format. Records without
   * it come from engines that predate it and are filed as Standard, tagged format-not-reported.
   */
  format?: string;
  seats: [SeatRecord, SeatRecord];
  games: GameRecordGame[];
  /** True once the match is over. Partial records may be sent and updated with the same recordId. */
  complete: boolean;
  /**
   * Seat index of the match winner when a concession, kick or disconnect decided it. Without it
   * the winner is whoever won more games. A player who wins game 1 and then concedes during
   * sideboarding loses the match 1-0 in games.
   */
  matchWinner?: 0 | 1;
  /** Attach to this session. Without it, the match goes to the day's "Engine games" exploration session. */
  sessionId?: string;
  /**
   * Set by the engine when the game itself broke the session's rules, such as a takeback,
   * revealed hand or manual state edit. Downgrades the match to exploration.
   */
  downgradeTo?: Extract<SessionMode, 'exploration'>;
  /** How much help the game table gave both players. Engines that predate it leave it out. */
  assist?: AssistMode;
  /** True if any card was played in manual mode because the engine doesn't support it. */
  usedManualMode?: boolean;
  startedAt?: string;
}

/** What an engine integration provides. Only `toGameRecord` is needed for automatic tracking. */
export interface EngineAdapter<NativeLog = unknown> {
  info: EngineInfo;
  /** Turn the engine's native log/replay into a GameRecord. */
  toGameRecord(log: NativeLog): GameRecord;
  /** Optional: a URL that opens the engine's replay for a record. */
  replayUrl?(recordId: string): string | undefined;
}

/** Basic shape check for records arriving over HTTP. Returns a list of problems, empty when valid. */
export function validateGameRecord(r: any): string[] {
  const p: string[] = [];
  if (!r || typeof r !== 'object') return ['Body must be a JSON object.'];
  if (!r.engine?.name || !r.engine?.version) p.push('engine.name and engine.version are required.');
  if (!r.recordId || typeof r.recordId !== 'string') p.push('recordId is required.');
  if (r.format !== undefined && (typeof r.format !== 'string' || !Object.hasOwn(FORMATS, r.format))) p.push(`format must be one of ${Object.keys(FORMATS).join(', ')}.`);
  if (!Array.isArray(r.seats) || r.seats.length !== 2) p.push('seats must have exactly two entries.');
  else r.seats.forEach((s: any, i: number) => {
    if (!s?.player) p.push(`seats[${i}].player is required.`);
    if (!s?.deck && !s?.deckVersionId) p.push(`seats[${i}] needs deck or deckVersionId.`);
    if (s?.deck && typeof s.deck !== 'string') p.push(...entryProblems(s.deck, `seats[${i}].deck`));
  });
  if (!Array.isArray(r.games)) p.push('games must be an array.');
  else r.games.forEach((g: any, i: number) => {
    if (![0, 1].includes(g?.onPlay)) p.push(`games[${i}].onPlay must be 0 or 1.`);
    if (![0, 1, null].includes(g?.winner)) p.push(`games[${i}].winner must be 0, 1, or null.`);
  });
  if (typeof r.complete !== 'boolean') p.push('complete must be true or false.');
  if (r.complete === true && Array.isArray(r.games) && r.games.length === 0) p.push('A complete match needs at least one game.');
  if (r.downgradeTo !== undefined && r.downgradeTo !== 'exploration') p.push('downgradeTo can only be "exploration".');
  if (r.matchWinner !== undefined && ![0, 1].includes(r.matchWinner)) p.push('matchWinner must be 0 or 1.');
  if (r.assist !== undefined && !ASSIST_MODES.includes(r.assist)) p.push(`assist must be one of ${ASSIST_MODES.join(', ')}.`);
  return p;
}

/** Problems with a `{ main, side }` list sent as JSON. Quantities must be positive whole numbers. */
export function entryProblems(lists: any, where = 'deck'): string[] {
  const p: string[] = [];
  if (!lists || typeof lists !== 'object' || !Array.isArray(lists.main)) return [`${where}.main must be a list of { name, qty }.`];
  if (lists.side !== undefined && !Array.isArray(lists.side)) p.push(`${where}.side must be a list of { name, qty }.`);
  for (const zone of ['main', 'side'] as const) {
    (lists[zone] ?? []).forEach((e: any, i: number) => {
      if (!e || typeof e.name !== 'string' || !e.name.trim()) p.push(`${where}.${zone}[${i}].name is required.`);
      if (!Number.isInteger(e?.qty) || e.qty <= 0) p.push(`${where}.${zone}[${i}].qty must be a positive whole number.`);
    });
  }
  return p;
}
