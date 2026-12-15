/**
 * Simulated matchup results. Kept apart from matches people played: they live in their own
 * collection, arrive through their own endpoint, and have their own grid. The spec's evidence
 * labels say sources are shown side by side and never merged into one number.
 *
 * A simulator report (sim/ in the repo, `hillsim run`) holds one study per pairing and an
 * identical-list control per deck. POST it as-is to /api/ingest/sim.
 */
import { isFocus, type Deck, type Id } from './model.ts';
import type { Record3 } from './stats.ts';
import { FORMATS } from './legality.ts';

export interface Interval { p: number; lo: number; hi: number }

export interface SimDeckIn {
  name: string; hash: string; pilot: string; list: string; unverified: { name: string; status: string; note?: string }[];
  /**
   * Sideboarding in games 2 and 3: where the plan came from and what it swaps (best of three).
   * `note` says where the plan isn't the team's guide as written (no exact 75, no frozen guide,
   * conditional branches skipped...); hillsim puts it in `summary` too.
   */
  board?: { source: 'guide' | 'default' | 'none'; summary: string; note?: string; games_play: number; games_draw: number };
}

/** How the decks sideboarded in a report: frozen guides (default plan where none fits), the default plan, or not at all. */
export type BoardMode = 'guides' | 'default' | 'none';
/** Reports from before sideboarding have no mode: nobody sideboarded. */
export const boardMode = (m: unknown): BoardMode => (m === 'guides' || m === 'default' ? m : 'none');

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
  match_points?: number | null;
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
  /** The format every study was played in. Reports without it are Standard (hillsim plays Standard only). */
  format?: string;
  engine: { name: string; version: string };
  board?: BoardMode;
  studies: SimStudyIn[];
  controls: SimControlIn[];
}

/** One stored study. Side A and B are deck versions in the registry. */
export interface SimStudy {
  id: Id;
  /** The simulator's study id: a hash of decks, pilots, seeds and engine version. */
  studyId: string;
  /** Both lists are decks of this format. Unset on studies stored before formats were recorded: Standard. */
  format?: string;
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
  /** Match points per round, best of three only. */
  matchPoints?: number;
  unresolved: { unfinished: number; engineErrors: number };
  meanTurns: number;
  label: string;
  caveats: string[];
  unverified: { a: number; b: number };
  /** Identical-list control for each side's deck and pilot, if the report had one. */
  controls: { a?: boolean; b?: boolean };
  digest: string;
  replayCheck: string;
  /**
   * Best of three: how each side sideboarded. Unset on studies stored before sideboarding: nobody did.
   * aNote/bNote: where a side's plan isn't its guide as written (also inside a/b).
   */
  board?: { mode: BoardMode; a?: string; b?: string; aNote?: string; bNote?: string };
  receivedAt: string;
}

export function validateSimReport(r: any): string[] {
  const p: string[] = [];
  if (!r || typeof r !== 'object') return ['Body must be a JSON object.'];
  if (!str(r.engine?.name) || !str(r.engine?.version)) p.push('engine.name and engine.version are required.');
  if (r.format !== undefined && !(typeof r.format === 'string' && Object.hasOwn(FORMATS, r.format))) p.push(`format must be one of ${Object.keys(FORMATS).join(', ')}.`);
  if (!Array.isArray(r.studies) || !r.studies.length) p.push('studies must be a non-empty array.');
  else r.studies.forEach((s: any, i: number) => {
    const at = `studies[${i}]`;
    if (!str(s?.id)) p.push(`${at}.id is required.`);
    for (const side of ['a', 'b']) {
      const d = s?.[side];
      if (!str(d?.name) || !str(d?.list) || !str(d?.hash) || !str(d?.pilot)) p.push(`${at}.${side} needs name, list, hash and pilot.`);
      if (d?.unverified !== undefined && !Array.isArray(d.unverified)) p.push(`${at}.${side}.unverified must be a list.`);
    }
    for (const k of ['games', 'on_play', 'on_draw', 'game1']) if (!isRecord(s?.[k])) p.push(`${at}.${k} must be { w, l, d }.`);
    for (const k of ['post_board', 'matches']) if (s?.[k] != null && !isRecord(s[k])) p.push(`${at}.${k} must be { w, l, d } or null.`);
    if (s?.match_points != null && !num(s.match_points)) p.push(`${at}.match_points must be a number.`);
    if (!isInterval(s?.win_rate)) p.push(`${at}.win_rate needs numbers p, lo and hi.`);
    if (!Array.isArray(s?.unresolved_range) || s.unresolved_range.length !== 2 || !s.unresolved_range.every(num)) p.push(`${at}.unresolved_range must be two numbers.`);
    if (!['game1', 'bo3'].includes(s?.unit)) p.push(`${at}.unit must be game1 or bo3.`);
    for (const k of ['pairs', 'base_seed', 'mean_turns']) if (!num(s?.[k])) p.push(`${at}.${k} must be a number.`);
    for (const k of ['label', 'digest', 'replay_check']) if (typeof s?.[k] !== 'string') p.push(`${at}.${k} must be text.`);
    if (s?.caveats !== undefined && !(Array.isArray(s.caveats) && s.caveats.every((c: unknown) => typeof c === 'string'))) p.push(`${at}.caveats must be a list of text.`);
    for (const side of ['a', 'b']) {
      const b = s?.[side]?.board;
      if (b === undefined) continue;
      if (!b || typeof b.summary !== 'string') p.push(`${at}.${side}.board needs a summary.`);
      else if (b.note !== undefined && typeof b.note !== 'string') p.push(`${at}.${side}.board.note must be text.`);
    }
    const u = s?.unresolved;
    if (!u || !Number.isInteger(u.unfinished) || !Number.isInteger(u.engine_errors)) p.push(`${at}.unresolved needs unfinished and engine_errors counts.`);
  });
  if (r.board !== undefined && !['guides', 'default', 'none'].includes(r.board)) p.push('board must be guides, default or none.');
  if (r.controls !== undefined && !(Array.isArray(r.controls) && r.controls.every((c: any) => str(c?.hash) && str(c?.pilot) && typeof c?.pass === 'boolean'))) p.push('controls must be a list of { hash, pilot, pass }.');
  return p;
}

const str = (x: unknown): x is string => typeof x === 'string' && x.length > 0;
const num = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x);
const isInterval = (x: any) => !!x && [x.p, x.lo, x.hi].every(num);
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
  game1: Record3;
  postBoard?: Record3;
  matches?: Record3;
  matchPoints?: number;
  pilot: string;
  oppPilot: string;
  unverified: number;
  oppUnverified: number;
  controls: { me?: boolean; opp?: boolean };
  /** How each side sideboarded, in a line. */
  board: { me?: string; opp?: string };
  /** Where a side's sideboard plan isn't its guide as written. */
  boardNotes: { me?: string; opp?: string };
}

export interface SimMatrix { rows: { deck: Deck; cells: Record<Id, SimCell> }[]; columns: Deck[]; pilots: string[]; pilot: string }

const BOARD_LABEL: Record<BoardMode, string> = { guides: '', default: ', default sideboarding', none: ', no sideboarding' };

/**
 * The pilot both sides used (or "a / b" when they differ), with the unit when it isn't best of three
 * and the sideboarding when it isn't guides. Results with different sideboarding never share a grid.
 */
export const pilotKey = (s: Pick<SimStudy, 'aPilot' | 'bPilot' | 'unit' | 'board'>) =>
  (s.aPilot === s.bPilot ? s.aPilot : [s.aPilot, s.bPilot].sort().join(' / ')) + (s.unit === 'bo3' ? BOARD_LABEL[boardMode(s.board?.mode)] : ', game 1');

const flip = (r: Record3): Record3 => ({ w: r.l, l: r.w, d: r.d });
const mp = (r: Record3) => (r.w + r.l + r.d ? (3 * r.w + r.d) / (r.w + r.l + r.d) : undefined);

/**
 * The newest study for each pair of decks with one pilot setup, shown from both sides. Every deck
 * in a shown study is a row. Pilot setups are never mixed in one grid; `pilot` picks one, and the
 * default is the one with the most studies.
 */
export function buildSimMatrix(decks: Deck[], versions: { id: Id; deckId: Id }[], studiesAll: SimStudy[], pilot?: string, format = 'standard'): SimMatrix {
  const deckOf = new Map(versions.map((v) => [v.id, v.deckId]));
  const dById = new Map(decks.map((d) => [d.id, d]));
  const inFormat = (versionId: Id) => dById.get(deckOf.get(versionId) ?? '')?.format === format;
  const all = studiesAll.filter((s) => (s.format ?? 'standard') === format && inFormat(s.aVersionId) && inFormat(s.bVersionId));
  const counts = new Map<string, number>();
  for (const s of all) counts.set(pilotKey(s), (counts.get(pilotKey(s)) ?? 0) + 1);
  const pilots = [...counts.keys()].sort((x, y) => counts.get(y)! - counts.get(x)! || x.localeCompare(y));
  const chosen = pilot && counts.has(pilot) ? pilot : pilots[0] ?? '';
  const studies = all.filter((s) => pilotKey(s) === chosen);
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
        game1: flipped ? flip(s.game1) : s.game1,
        postBoard: s.postBoard && (flipped ? flip(s.postBoard) : s.postBoard),
        matches: s.matches && (flipped ? flip(s.matches) : s.matches),
        matchPoints: s.matches ? mp(flipped ? flip(s.matches) : s.matches) : undefined,
        pilot: flipped ? s.bPilot : s.aPilot,
        oppPilot: flipped ? s.aPilot : s.bPilot,
        unverified: flipped ? s.unverified.b : s.unverified.a,
        oppUnverified: flipped ? s.unverified.a : s.unverified.b,
        controls: flipped ? { me: s.controls.b, opp: s.controls.a } : { me: s.controls.a, opp: s.controls.b },
        board: flipped ? { me: s.board?.b, opp: s.board?.a } : { me: s.board?.a, opp: s.board?.b },
        boardNotes: flipped ? { me: s.board?.bNote, opp: s.board?.aNote } : { me: s.board?.aNote, opp: s.board?.bNote },
      };
    };
    put(a, b, false);
    put(b, a, true);
  }
  const ids = [...rows.keys()].map((id) => dById.get(id)!).sort((x, y) => (isFocus(x) === isFocus(y) ? x.name.localeCompare(y.name) : isFocus(x) ? -1 : 1));
  return { rows: ids.map((deck) => ({ deck, cells: rows.get(deck.id)! })), columns: ids, pilots, pilot: chosen };
}
