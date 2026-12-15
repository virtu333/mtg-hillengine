import { isFocus, type AssistMode, type Deck, type DeckVersion, type Match, type Session, type SessionMode } from './model.ts';
import { emptyRecord, played, wilson, winRate, type Record3 } from './stats.ts';

export interface CellStats {
  matches: Record3;
  games: Record3;
  game1: Record3;
  postBoard: Record3;
  onPlay: Record3;
  onDraw: Record3;
  interval: { lo: number; hi: number; p: number };
  lossReasons: Record<string, number>;
}

export interface MatrixRow { deck: Deck; cells: Record<string, CellStats>; field?: { winRate: number; coverage: number } }
export interface Matrix { rows: MatrixRow[]; columns: Deck[]; format?: string; modes: SessionMode[]; excludedMatches: number }

export function matchMode(m: Match, sessions: Map<string, Session>): SessionMode {
  return m.modeOverride ?? sessions.get(m.sessionId)?.mode ?? 'exploration';
}

function bump(r: Record3, res: 'w' | 'l' | 'd') { r[res]++; }

function emptyCell(): CellStats {
  return { matches: emptyRecord(), games: emptyRecord(), game1: emptyRecord(), postBoard: emptyRecord(), onPlay: emptyRecord(), onDraw: emptyRecord(), interval: { lo: 0, hi: 1, p: NaN }, lossReasons: {} };
}

/** Who won a match: the recorded winner of a conceded match, otherwise more game wins; equal is a draw. */
export function matchResult(m: Match): 'a' | 'b' | 'draw' {
  if (m.winner) return m.winner;
  const a = m.games.filter((g) => g.winner === 'a').length;
  const b = m.games.filter((g) => g.winner === 'b').length;
  return a > b ? 'a' : b > a ? 'b' : 'draw';
}

/**
 * The format of a match stored before matches carried one: the one format its decks share.
 * Unset, with the reason, when a deck is missing or the decks disagree; such a match counts in
 * no format's results until someone settles it.
 */
export function inferFormat(m: Pick<Match, 'aVersionId' | 'bVersionId' | 'bDeckId'>, versions: Map<string, Pick<DeckVersion, 'deckId'>>, decks: Map<string, Pick<Deck, 'format' | 'name'>>): { format?: string; reason?: string } {
  const ids = [versions.get(m.aVersionId)?.deckId, m.bVersionId ? versions.get(m.bVersionId)?.deckId : undefined, m.bDeckId];
  if (!ids[0] || !decks.has(ids[0])) return { reason: "Our deck version isn't in the registry." };
  const formats = new Set(ids.flatMap((id) => (id && decks.get(id) ? [decks.get(id)!.format] : [])));
  if (formats.size > 1) return { reason: `The decks are from different formats: ${[...formats].join(' and ')}.` };
  return { format: [...formats][0] };
}

/** Matches with their format: their own, or for older matches the one their decks agree on. */
export function resolveFormats<M extends Match>(matches: M[], versions: DeckVersion[], decks: Deck[]): M[] {
  const vById = new Map(versions.map((v) => [v.id, v]));
  const dById = new Map(decks.map((d) => [d.id, d]));
  return matches.map((m) => (m.format ? m : { ...m, format: inferFormat(m, vById, dById).format }));
}

/**
 * Whether the workspace made this session to file games into: the day's team games, engine
 * games or ladder session. Question days are left out: older ones can't be told from sessions
 * made by hand.
 */
export function isDaySession(s: Pick<Session, 'title' | 'mode'>): boolean {
  return (s.mode === 'ladder' && s.title === 'Leagues and ladder') || (s.mode === 'counted' && s.title === 'Team games') || (s.mode === 'exploration' && s.title.startsWith('Engine games '));
}

/** The one format a session holds, if it holds one: its own, or Standard for an older day session. Sessions made by hand hold any. */
export function sessionFormat(s: Pick<Session, 'title' | 'mode' | 'format'>): string | undefined {
  return s.format ?? (isDaySession(s) ? 'standard' : undefined);
}

/** The day a match was played: its session's date. */
export function matchDate(m: Pick<Match, 'sessionId' | 'createdAt'>, sessions: Map<string, Session>): string {
  return sessions.get(m.sessionId)?.date ?? m.createdAt.slice(0, 10);
}

/** The opponent's deck: from the exact list when known, otherwise the archetype. */
export function opponentDeckId(m: Pick<Match, 'bVersionId' | 'bDeckId'>, versions: Map<string, DeckVersion>): string | undefined {
  return (m.bVersionId && versions.get(m.bVersionId)?.deckId) || m.bDeckId;
}

/** Cells with fewer matches are shown as a bare record and left out of the field estimate. */
export const MIN_MATCHES = 3;

export interface MatrixOptions {
  /**
   * Only matches played in this format, between decks of this format. Leaving it out pools
   * every format, as the grid did before matches carried one: only the Standard reconciliation uses that.
   */
  format?: string;
  /**
   * Only matches played on or after `from` and on or before `to` (YYYY-MM-DD, the session's
   * date). A format that rotates or gets a ban is a new environment from that day on.
   */
  from?: string;
  to?: string;
  modes: SessionMode[];
  /** Only count our decks' newest version. */
  currentOnly: boolean;
  /**
   * Only matches played with one of these kinds of table help (rehearsal, practice, review).
   * Matches that don't say (logged by hand, older engine records) are left out when it is set.
   */
  assist?: AssistMode[];
}

/**
 * Matchup matrix from the focus decks' point of view (every deck that played, when none is pinned).
 * Every complete match in the chosen modes counts once for each side that has a row. Exploration is never counted unless asked.
 */
export function buildMatrix(decks: Deck[], versions: DeckVersion[], sessions: Session[], matches: Match[], opts: MatrixOptions): Matrix {
  const vById = new Map(versions.map((v) => [v.id, v]));
  const sById = new Map(sessions.map((s) => [s.id, s]));
  const dById = new Map(decks.map((d) => [d.id, d]));
  const latest = new Map<string, number>();
  // Current means the newest version on the deck's main line; variants show up with all versions.
  for (const v of versions) if (!v.variant) latest.set(v.deckId, Math.max(latest.get(v.deckId) ?? 0, v.number));

  const inFormat = (d?: Deck) => !!d && (opts.format === undefined || d.format === opts.format);
  const ours = decks.filter((d) => isFocus(d) && !d.archived && inFormat(d));
  const rows = new Map<string, MatrixRow>(ours.map((d) => [d.id, { deck: d, cells: {} }]));
  // With nothing pinned, every deck that has played gets a row.
  const anyRow = !ours.length;
  const colIds = new Set<string>();
  let excluded = 0;

  for (const m of matches) {
    if (opts.format !== undefined && m.format !== opts.format) continue;
    const date = matchDate(m, sById);
    if ((opts.from && date < opts.from) || (opts.to && date > opts.to)) continue;
    if (!m.complete || !m.games.length || !opts.modes.includes(matchMode(m, sById))) { excluded++; continue; }
    if (opts.assist && !(m.assist && opts.assist.includes(m.assist))) { excluded++; continue; }
    const result = matchResult(m);
    for (const side of ['a', 'b'] as const) {
      const me = side === 'a' ? vById.get(m.aVersionId) : m.bVersionId ? vById.get(m.bVersionId) : undefined;
      const oppDeck = side === 'a' ? opponentDeckId(m, vById) : vById.get(m.aVersionId)?.deckId;
      if (!me || !oppDeck || !inFormat(dById.get(oppDeck))) continue;
      let row = rows.get(me.deckId);
      const meDeck = dById.get(me.deckId);
      if (!row && anyRow && meDeck && !meDeck.archived && inFormat(meDeck)) rows.set(me.deckId, row = { deck: meDeck, cells: {} });
      if (!row) continue;
      if (opts.currentOnly && me.number !== latest.get(me.deckId)) continue;
      if (me.deckId === oppDeck) continue; // mirrors of the same deck say nothing about it
      colIds.add(oppDeck);
      const cell = (row.cells[oppDeck] ??= emptyCell());
      // Match-level reasons are written from side A's point of view.
      const matchReasons = side === 'a' ? (m.lossReasons ?? []).filter((x) => x.trim()) : [];
      let lostAny = false;
      bump(cell.matches, result === 'draw' ? 'd' : result === side ? 'w' : 'l');
      const sorted = [...m.games].sort((x, y) => x.number - y.number);
      sorted.forEach((g, i) => {
        const r = g.winner === 'draw' ? 'd' : g.winner === side ? 'w' : 'l';
        bump(cell.games, r);
        bump(i === 0 ? cell.game1 : cell.postBoard, r);
        const onPlay = side === 'a' ? g.aOnPlay : !g.aOnPlay;
        bump(onPlay ? cell.onPlay : cell.onDraw, r);
        if (r === 'l') {
          lostAny = true;
          const tag = g.lossReason?.trim() || (matchReasons.length ? '' : 'Untagged');
          if (tag) cell.lossReasons[tag] = (cell.lossReasons[tag] ?? 0) + 1;
        }
      });
      if (lostAny) for (const tag of matchReasons) cell.lossReasons[tag] = (cell.lossReasons[tag] ?? 0) + 1;
    }
  }
  for (const row of rows.values()) {
    let wsum = 0, share = 0;
    for (const [oppId, cell] of Object.entries(row.cells)) {
      const n = played(cell.matches);
      cell.interval = wilson(cell.matches.w + cell.matches.d / 2, n);
      const s = dById.get(oppId)?.fieldShare;
      if (s && n >= MIN_MATCHES) { wsum += s * winRate(cell.matches); share += s; }
    }
    if (share > 0) row.field = { winRate: wsum / share, coverage: share };
  }
  const columns = [...colIds].map((id) => dById.get(id)!).filter(Boolean)
    .sort((a, b) => (b.fieldShare ?? 0) - (a.fieldShare ?? 0) || a.name.localeCompare(b.name));
  return { rows: [...rows.values()], columns, format: opts.format, modes: opts.modes, excludedMatches: excluded };
}
