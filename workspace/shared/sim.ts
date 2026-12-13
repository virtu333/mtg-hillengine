/**
 * Simulated matchup results. Kept apart from matches people played: they live in their own
 * collection, arrive through their own endpoint, and have their own grid. The spec's evidence
 * labels say sources are shown side by side and never merged into one number.
 *
 * A simulator report (sim/ in the repo, `hillsim run`) holds one study per pairing and an
 * identical-list control per deck. POST it as-is to /api/ingest/sim.
 */
import type { Deck, Id } from './model.ts';
import type { Record3 } from './stats.ts';

export interface Interval { p: number; lo: number; hi: number }

export interface SimDeckIn { name: string; hash: string; pilot: string; list: string; unverified: { name: string; status: string; note?: string }[] }

/** A study as the simulator writes it. */
export interface SimStudyIn {
  id: string;
  a: SimDeckIn;
  b: SimDeckIn;
  base_seed: number;
  pairs: number;
  unit: 'game1' | 'bo3';
  games: Record3;
  win_rate: Interval;
  unresolved_range: [number, number];
  on_play: Record3;
  on_draw: Record3;
  game1: Record3;
  post_board: Record3 | null;
  matches: Record3 | null;
  unresolved: { unfinished: number; engine_errors: number; samples: [number, string][] };
  mean_turns: number;
  label: string;
  caveats: string[];
  digest: string;
  replay_check: string;
}

export interface SimControlIn { deck: string; hash: string; pilot: string; games: number; seat0: Record3; seat0_rate: Interval; pass: boolean }

export interface SimReport {
  tool: { name: string; version: string };
  engine: { name: string; version: string };
  studies: SimStudyIn[];
  controls: SimControlIn[];
}

/** One stored study. Side A and B are deck versions in the registry. */
export interface SimStudy {
  id: Id;
  /** The simulator's study id: a hash of decks, pilots, seeds and engine version. */
  studyId: string;
  tool: { name: string; version: string };
  engine: { name: string; version: string };
  aVersionId: Id;
  bVersionId: Id;
  aPilot: string;
  bPilot: string;
  unit: 'game1' | 'bo3';
  pairs: number;
  baseSeed: number;
  games: Record3;
  winRate: Interval;
  unresolvedRange: [number, number];
  onPlay: Record3;
  onDraw: Record3;
  game1: Record3;
  postBoard?: Record3;
  matches?: Record3;
  unresolved: { unfinished: number; engineErrors: number };
  meanTurns: number;
  label: string;
  caveats: string[];
  unverified: { a: number; b: number };
  /** Identical-list control for each side's deck and pilot, if the report had one. */
  controls: { a?: boolean; b?: boolean };
  digest: string;
  replayCheck: string;
  receivedAt: string;
}

export function validateSimReport(r: any): string[] {
  const p: string[] = [];
  if (!r || typeof r !== 'object') return ['Body must be a JSON object.'];
  if (!r.engine?.name || !r.engine?.version) p.push('engine.name and engine.version are required.');
  if (!Array.isArray(r.studies) || !r.studies.length) p.push('studies must be a non-empty array.');
  else r.studies.forEach((s: any, i: number) => {
    if (!s?.id || typeof s.id !== 'string') p.push(`studies[${i}].id is required.`);
    for (const side of ['a', 'b']) if (typeof s?.[side]?.list !== 'string' || !s[side].name) p.push(`studies[${i}].${side} needs name and list.`);
    for (const k of ['games', 'on_play', 'on_draw', 'game1']) if (!isRecord(s?.[k])) p.push(`studies[${i}].${k} must be { w, l, d }.`);
    if (!s?.win_rate || typeof s.win_rate.p !== 'number') p.push(`studies[${i}].win_rate is required.`);
  });
  if (r.controls !== undefined && !Array.isArray(r.controls)) p.push('controls must be an array.');
  return p;
}

const isRecord = (x: any) => !!x && [x.w, x.l, x.d].every((n) => Number.isInteger(n) && n >= 0);

/** A study from one deck's side. */
export interface SimCell {
  study: SimStudy;
  /** True when the row deck was side B, so the numbers below are flipped. */
  flipped: boolean;
  games: Record3;
  winRate: Interval;
  onPlay: Record3;
  onDraw: Record3;
  pilot: string;
  oppPilot: string;
  unverified: number;
  oppUnverified: number;
  controls: { me?: boolean; opp?: boolean };
}

export interface SimMatrix { rows: { deck: Deck; cells: Record<Id, SimCell> }[]; columns: Deck[] }

const flip = (r: Record3): Record3 => ({ w: r.l, l: r.w, d: r.d });

/** The newest study for each pair of decks, shown from both sides. Every deck in a study is a row. */
export function buildSimMatrix(decks: Deck[], versions: { id: Id; deckId: Id }[], studies: SimStudy[]): SimMatrix {
  const deckOf = new Map(versions.map((v) => [v.id, v.deckId]));
  const dById = new Map(decks.map((d) => [d.id, d]));
  const rows = new Map<Id, Record<Id, SimCell>>();
  const sorted = [...studies].sort((x, y) => x.receivedAt.localeCompare(y.receivedAt));
  for (const s of sorted) {
    const a = deckOf.get(s.aVersionId), b = deckOf.get(s.bVersionId);
    if (!a || !b || a === b || !dById.has(a) || !dById.has(b)) continue;
    const put = (me: Id, opp: Id, flipped: boolean) => {
      const cells = rows.get(me) ?? {};
      rows.set(me, cells);
      cells[opp] = {
        study: s, flipped,
        games: flipped ? flip(s.games) : s.games,
        winRate: flipped ? { p: 1 - s.winRate.p, lo: 1 - s.winRate.hi, hi: 1 - s.winRate.lo } : s.winRate,
        onPlay: flipped ? flip(s.onDraw) : s.onPlay,
        onDraw: flipped ? flip(s.onPlay) : s.onDraw,
        pilot: flipped ? s.bPilot : s.aPilot,
        oppPilot: flipped ? s.aPilot : s.bPilot,
        unverified: flipped ? s.unverified.b : s.unverified.a,
        oppUnverified: flipped ? s.unverified.a : s.unverified.b,
        controls: flipped ? { me: s.controls.b, opp: s.controls.a } : { me: s.controls.a, opp: s.controls.b },
      };
    };
    put(a, b, false);
    put(b, a, true);
  }
  const ids = [...rows.keys()].map((id) => dById.get(id)!).sort((x, y) => (x.kind === y.kind ? x.name.localeCompare(y.name) : x.kind === 'ours' ? -1 : 1));
  return { rows: ids.map((deck) => ({ deck, cells: rows.get(deck.id)! })), columns: ids };
}
