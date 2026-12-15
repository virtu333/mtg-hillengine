/**
 * Outside matchup data: win-rate matrices other people publish (MTGDecks, event coverage).
 * Kept apart from matches the team played and from simulated results, like the simulator's grid:
 * its own collection, endpoint and grid, never merged into another source's number.
 *
 * A report names workspace decks directly. Which outside archetype each deck was read as is kept
 * with the report, because archetype names differ between sites and the mapping is a judgment call.
 * A report can also carry a deck pick computed from it (sim/analysis/pick.py), shown under the grid.
 */
import { isFocus, type Deck, type Id } from './model.ts';
import { FORMATS } from './legality.ts';
import { wilson } from './stats.ts';
import type { Interval } from './sim.ts';

export interface OutsideCellIn { a: string; b: string; wins: number; n: number }

/** Low, middle and high of a range: 10th percentile, median, 90th percentile. */
export type Range3 = [number, number, number];

export interface PickRow {
  deck: string;
  /** Match win rate against the expected room. */
  room: Range3;
  /** Match win rate against the day-two field. */
  bracket: Range3;
  /** Chance of 6 or more wins in 9 rounds. */
  day2: Range3;
  /** Chance of 11 or more wins in 15 rounds. */
  r11: Range3;
  /** Share of draws in which this deck had the best chance of 11 wins. */
  bestShare: number;
}

export interface PickScenario { name: string; rows: PickRow[] }

export interface OutsideReport {
  id: string;
  /** The format the numbers are from. Deck names are looked up among this format's decks. Without it: Standard. */
  format?: string;
  source: string;
  url?: string;
  /** What the numbers cover, e.g. "All events, 2026-10-15 to 2026-12-14". */
  window: string;
  fetchedAt: string;
  label: string;
  note?: string;
  /** Workspace deck name to the outside archetype it was read as. */
  archetypes: Record<string, string>;
  cells: OutsideCellIn[];
  /** Each deck's record against everyone in the outside data, not only the decks here. */
  overall?: { deck: string; wins: number; n: number }[];
  pick?: { title: string; note?: string; scenarios: PickScenario[] };
}

export interface OutsideStudy extends OutsideReport { receivedAt: string }

export interface OutsideCell { wins: number; n: number; winRate: Interval }

export interface OutsideMatrix {
  studies: { id: string; source: string; window: string; fetchedAt: string }[];
  study?: Omit<OutsideStudy, 'cells' | 'overall'>;
  rows: { deck: Deck; cells: Record<Id, OutsideCell>; overall?: OutsideCell; field?: { winRate: number; coverage: number } }[];
  columns: Deck[];
}

const isRange = (r: unknown) => Array.isArray(r) && r.length === 3 && r.every((x) => typeof x === 'number' && x >= 0 && x <= 1);

export function validateOutsideReport(r: any): string[] {
  const p: string[] = [];
  if (r?.format !== undefined && !(typeof r.format === 'string' && Object.hasOwn(FORMATS, r.format))) p.push(`format must be one of ${Object.keys(FORMATS).join(', ')}.`);
  if (!r || typeof r !== 'object') return ['Body must be an object.'];
  for (const k of ['id', 'source', 'window', 'fetchedAt', 'label'] as const) if (typeof r[k] !== 'string' || !r[k].trim()) p.push(`${k} is required.`);
  if (!r.archetypes || typeof r.archetypes !== 'object') p.push('archetypes is required.');
  if (!Array.isArray(r.cells) || !r.cells.length) p.push('cells must be a non-empty list.');
  else r.cells.forEach((c: any, i: number) => {
    if (typeof c?.a !== 'string' || typeof c?.b !== 'string' || c.a === c.b) p.push(`cells[${i}] needs two different deck names.`);
    if (!Number.isFinite(c?.wins) || !Number.isInteger(c?.n) || c.n <= 0 || c.wins < 0 || c.wins > c.n) p.push(`cells[${i}] needs 0 <= wins <= n and n > 0.`);
  });
  if (r.overall !== undefined && (!Array.isArray(r.overall) || r.overall.some((o: any) => typeof o?.deck !== 'string' || !(o.n > 0) || !(o.wins >= 0) || o.wins > o.n))) p.push('overall entries need a deck, wins and n.');
  if (r.pick !== undefined) {
    if (!Array.isArray(r.pick?.scenarios) || !r.pick.scenarios.length) p.push('pick needs scenarios.');
    else r.pick.scenarios.forEach((s: any, i: number) => {
      if (typeof s?.name !== 'string' || !Array.isArray(s.rows)) p.push(`pick.scenarios[${i}] needs a name and rows.`);
      else s.rows.forEach((row: any, j: number) => {
        if (typeof row?.deck !== 'string' || !['room', 'bracket', 'day2', 'r11'].every((k) => isRange(row[k])) || !(row.bestShare >= 0 && row.bestShare <= 1)) p.push(`pick.scenarios[${i}].rows[${j}] is malformed.`);
      });
    });
  }
  return p;
}

const cell = (wins: number, n: number): OutsideCell => ({ wins, n, winRate: wilson(wins, n) });

/** The newest report (or the one asked for), resolved to workspace decks by name. */
export function buildOutsideMatrix(decksAll: Deck[], studiesAll: OutsideStudy[], id?: string, format = 'standard'): OutsideMatrix {
  const decks = decksAll.filter((d) => d.format === format);
  const all = studiesAll.filter((s) => (s.format ?? 'standard') === format);
  const sorted = [...all].sort((x, y) => y.receivedAt.localeCompare(x.receivedAt));
  const studies = sorted.map((s) => ({ id: s.id, source: s.source, window: s.window, fetchedAt: s.fetchedAt }));
  const chosen = sorted.find((s) => s.id === id) ?? sorted[0];
  if (!chosen) return { studies, rows: [], columns: [] };
  const byName = new Map(decks.filter((d) => !d.archived).map((d) => [d.name.trim().toLowerCase(), d]));
  const find = (name: string) => byName.get(name.trim().toLowerCase());
  const cells = new Map<Id, Record<Id, OutsideCell>>();
  for (const c of chosen.cells) {
    const a = find(c.a), b = find(c.b);
    if (!a || !b || a.id === b.id) continue;
    (cells.get(a.id) ?? cells.set(a.id, {}).get(a.id)!)[b.id] = cell(c.wins, c.n);
    const back = cells.get(b.id) ?? cells.set(b.id, {}).get(b.id)!;
    if (!back[a.id]) back[a.id] = cell(c.n - c.wins, c.n);
  }
  const overall = new Map<Id, OutsideCell>();
  for (const o of chosen.overall ?? []) { const d = find(o.deck); if (d) overall.set(d.id, cell(o.wins, o.n)); }
  const ids = [...new Set([...cells.keys(), ...overall.keys()])].map((x) => decks.find((d) => d.id === x)!)
    .sort((x, y) => (isFocus(x) === isFocus(y) ? (y.fieldShare ?? 0) - (x.fieldShare ?? 0) || x.name.localeCompare(y.name) : isFocus(x) ? -1 : 1));
  const rows = ids.map((deck) => {
    const cs = cells.get(deck.id) ?? {};
    let w = 0, share = 0, total = 0;
    for (const opp of ids) {
      if (opp.id === deck.id || !opp.fieldShare) continue;
      total += opp.fieldShare;
      if (cs[opp.id]) { w += opp.fieldShare * cs[opp.id].winRate.p; share += opp.fieldShare; }
    }
    return { deck, cells: cs, overall: overall.get(deck.id), field: share ? { winRate: w / share, coverage: share / total } : undefined };
  });
  const { cells: _c, overall: _o, ...meta } = chosen;
  return { studies, study: meta, rows, columns: ids };
}
