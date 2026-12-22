/** Win rates from any source in one shape, and the chart that draws a deck's against the field. */
import { useEffect, useMemo, useRef, useState } from 'react';
import { useApi } from './ui.tsx';
import type { Deck } from './types.ts';
import type { Matrix } from '../shared/analytics.ts';
import { MIN_MATCHES } from '../shared/analytics.ts';
import type { OutsideMatrix } from '../shared/outside.ts';
import type { SimCell, SimMatrix } from '../shared/sim.ts';

export type Source = 'team' | 'outside' | 'sim';
export interface Rate { p: number; lo: number; hi: number; n: number; w?: number; l?: number; d?: number; /** Something about these numbers needs a look (simulated results). */ warn?: boolean }
export interface RateRow { deck: Deck; rates: Record<string, Rate>; field?: { winRate: number; coverage: number } }
export interface Rates { rows: RateRow[]; columns: Deck[] }

/** Field win rate over the matchups there are numbers for, weighted by how much each deck is played. */
function fieldOf(rates: Record<string, Rate>, columns: Deck[], self: string): RateRow['field'] {
  let total = 0, covered = 0, sum = 0;
  for (const c of columns) {
    if (!c.fieldShare || c.id === self) continue;
    total += c.fieldShare;
    const r = rates[c.id];
    if (!r?.n) continue;
    covered += c.fieldShare; sum += c.fieldShare * r.p;
  }
  return covered ? { winRate: sum / covered, coverage: covered / total } : undefined;
}

export const teamRates = (m: Matrix): Rates => ({
  columns: m.columns,
  rows: m.rows.map(({ deck, cells, field }) => ({
    deck, field,
    rates: Object.fromEntries(Object.entries(cells).map(([id, c]) => [id, { ...c.interval, p: c.interval.p, n: c.matches.w + c.matches.l + c.matches.d, ...c.matches }])),
  })),
});
export const outsideRates = (m: OutsideMatrix): Rates => ({
  columns: m.columns,
  rows: m.rows.map(({ deck, cells, field }) => ({ deck, field, rates: Object.fromEntries(Object.entries(cells).map(([id, c]) => [id, { ...c.winRate, n: c.n }])) })),
});
/** A simulated result to read with care: its sideboarding, a control, or some of its games went wrong. */
export const simWarns = (c: SimCell) => !!(c.boardNotes?.me || c.boardNotes?.opp) || c.controls.me === false || c.controls.opp === false || c.study.unresolved.engineErrors + c.study.unresolved.unfinished > 0 || c.study.replayCheck.startsWith('FAILED');

export const simRates = (m: SimMatrix): Rates => ({
  columns: m.columns,
  rows: m.rows.map(({ deck, cells }) => {
    const rates = Object.fromEntries(Object.entries(cells).map(([id, c]) => { const g = c.matches ?? c.games; return [id, { ...c.winRate, n: g.w + g.l + g.d, warn: simWarns(c) }]; }));
    return { deck, rates, field: fieldOf(rates, m.columns, deck.id) };
  }),
});

/** The outside win rates for a format. Undefined while loading. */
export function useOutsideRates(format: string) {
  const { data } = useApi<OutsideMatrix>(`/analytics/outside?format=${format}`);
  return useMemo(() => data && outsideRates(data), [data]);
}

/** Enough results to draw a bar: three matches for the team's own. */
export const drawable = (r?: Rate): r is Rate => !!r && r.n >= MIN_MATCHES;
/** Whether the likely range leaves out 50%. */
export const sure = (r: Rate) => r.lo > 0.5 || r.hi < 0.5;
export const p100 = (x: number) => Math.round(x * 100);

/** The decks a chart shows, most played first, with what is left over. */
export function field(columns: Deck[], max = 10): { shown: Deck[]; rest: Deck[] } {
  const known = columns.filter((d) => (d.fieldShare ?? 0) > 0).sort((a, b) => b.fieldShare! - a.fieldShare!);
  // A new format has no shares yet: then every deck counts the same.
  const ranked = known.length ? known : columns;
  const shown = ranked.slice(0, max);
  return { shown, rest: columns.filter((d) => !shown.includes(d)) };
}

/** The element's width, followed as it changes. */
export function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(el.clientWidth);
    const o = new ResizeObserver(() => setWidth(el.clientWidth));
    o.observe(el);
    return () => o.disconnect();
  }, []);
  return [ref, width] as const;
}

/** Bars stop 27 points from even; one that goes further is drawn with a cut. */
const REACH = 0.27;

/** Where each deck sits across the chart: as wide as its share of the field. */
export function slots(decks: Deck[], width: number, gap: number): { deck: Deck; x: number; w: number }[] {
  const share = (d: Deck) => d.fieldShare || (decks.some((x) => x.fieldShare) ? 0 : 1);
  const total = decks.reduce((n, d) => n + share(d), 0);
  const free = Math.max(0, width - gap * (decks.length - 1));
  let x = 0;
  return decks.map((deck) => { const w = (share(deck) / total) * free; const s = { deck, x, w }; x += w + gap; return s; });
}

export const rateTitle = (name: string, opp: string, r: Rate, source: Source) =>
  `${name} against ${opp}: ${p100(r.p)}%, likely ${p100(r.lo)} to ${p100(r.hi)}. ${r.n} ${source === 'sim' ? 'simulated matches' : r.n === 1 ? 'match' : 'matches'}.`;

/**
 * A deck against the field: one bar per opponent, as wide as that deck's share, up for winning and
 * down for losing. Full color when the likely range leaves out 50%, pale while it could be even.
 */
export function Skyline({ row, decks, source, height, small, selected, onSelect }: { row: RateRow; decks: Deck[]; source: Source; height: number; small?: boolean; selected?: string; onSelect?: (id: string) => void }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const mid = height / 2, room = mid - (small ? 2 : 19), gap = small ? 1.5 : 3;
  const at = slots(decks, width, gap);
  const label = `${row.deck.name}: ${at.flatMap(({ deck }) => { const r = row.rates[deck.id]; return drawable(r) ? [`${deck.name} ${p100(r.p)}%`] : []; }).join(', ') || 'no results yet'}`;
  return (
    <div ref={ref} style={{ height, minWidth: 0 }}>
      {width > 0 && (
        <svg width={width} height={height} role="img" aria-label={label} className="skyline">
          {at.map(({ deck, x, w }) => {
            const r = row.rates[deck.id];
            const own = deck.id === row.deck.id;
            const click = onSelect && !own ? () => onSelect(deck.id) : undefined;
            const back = <rect x={x} y={0} width={w} height={height} className={selected === deck.id ? 'pick' : 'hit'} />;
            if (own || !drawable(r)) {
              const text = own ? 'mirror' : r?.n ? (r.w !== undefined ? `${r.w}–${r.l}` : String(r.n)) : '';
              return <g key={deck.id} onClick={click} className={click && 'press'}><title>{own ? 'The mirror' : r?.n ? `${row.deck.name} against ${deck.name}: ${r.n} so far` : `No results against ${deck.name} yet`}</title>{back}{!small && w > 26 && <text x={x + w / 2} y={mid - 7} className="dim">{text}</text>}</g>;
            }
            const v = Math.max(-REACH, Math.min(REACH, r.p - 0.5)), h = Math.max(1.5, (Math.abs(v) / REACH) * room), up = v >= 0;
            const y = up ? mid - h : mid, cut = Math.abs(r.p - 0.5) > REACH;
            return (
              <g key={deck.id} onClick={click} className={click && 'press'}>
                <title>{rateTitle(row.deck.name, deck.name, r, source)}</title>
                {back}
                <rect x={x + 0.5} y={y} width={Math.max(1, w - 1)} height={h} rx={2} className={`${up ? 'up' : 'down'}${sure(r) ? ' sure' : ''}`} />
                {!small && cut && <rect x={x - 1} y={up ? y + 7 : y + h - 10} width={w + 2} height={3} className="cut" />}
                {!small && w > 17 && <text x={x + w / 2} y={up ? y - 5 : y + h + 14} style={{ fontWeight: sure(r) ? 600 : 400 }}>{p100(r.p)}{r.warn ? '!' : ''}</text>}
              </g>
            );
          })}
          <line x1={0} x2={width} y1={mid} y2={mid} />
        </svg>
      )}
    </div>
  );
}
