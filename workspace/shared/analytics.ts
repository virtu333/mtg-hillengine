import type { Deck, DeckVersion, Match, Session, SessionMode } from './model.ts';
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
export interface Matrix { rows: MatrixRow[]; columns: Deck[]; modes: SessionMode[]; excludedMatches: number }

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

/** The opponent's deck: from the exact list when known, otherwise the archetype. */
export function opponentDeckId(m: Pick<Match, 'bVersionId' | 'bDeckId'>, versions: Map<string, DeckVersion>): string | undefined {
  return (m.bVersionId && versions.get(m.bVersionId)?.deckId) || m.bDeckId;
}

/** Cells with fewer matches are shown as a bare record and left out of the field estimate. */
export const MIN_MATCHES = 3;

export interface MatrixOptions {
  modes: SessionMode[];
  /** Only count our decks' newest version. */
  currentOnly: boolean;
}

/**
 * Matchup matrix from our decks' point of view. Every complete match in the chosen modes
 * counts once for each side that is one of our decks. Exploration is never counted unless asked.
 */
export function buildMatrix(decks: Deck[], versions: DeckVersion[], sessions: Session[], matches: Match[], opts: MatrixOptions): Matrix {
  const vById = new Map(versions.map((v) => [v.id, v]));
  const sById = new Map(sessions.map((s) => [s.id, s]));
  const dById = new Map(decks.map((d) => [d.id, d]));
  const latest = new Map<string, number>();
  // Current means the newest version on the deck's main line; variants show up with all versions.
  for (const v of versions) if (!v.variant) latest.set(v.deckId, Math.max(latest.get(v.deckId) ?? 0, v.number));

  const ours = decks.filter((d) => d.kind === 'ours' && !d.archived);
  const rows = new Map<string, MatrixRow>(ours.map((d) => [d.id, { deck: d, cells: {} }]));
  const colIds = new Set<string>();
  let excluded = 0;

  for (const m of matches) {
    if (!m.complete || !m.games.length || !opts.modes.includes(matchMode(m, sById))) { excluded++; continue; }
    const result = matchResult(m);
    for (const side of ['a', 'b'] as const) {
      const me = side === 'a' ? vById.get(m.aVersionId) : m.bVersionId ? vById.get(m.bVersionId) : undefined;
      const oppDeck = side === 'a' ? opponentDeckId(m, vById) : vById.get(m.aVersionId)?.deckId;
      if (!me || !oppDeck || !dById.has(oppDeck)) continue;
      const row = rows.get(me.deckId);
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
  return { rows: [...rows.values()], columns, modes: opts.modes, excludedMatches: excluded };
}
