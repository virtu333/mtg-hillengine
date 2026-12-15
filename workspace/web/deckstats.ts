import type { CardInfo, Entry } from './types.ts';
import { groupOf } from './decklist.tsx';

type Cards = Record<string, CardInfo>;
export const COLORS = ['W', 'U', 'B', 'R', 'G'] as const;
export const COLOR_NAMES: Record<string, string> = { W: 'White', U: 'Blue', B: 'Black', R: 'Red', G: 'Green' };

/**
 * Colored sources Frank Karsten suggests for a 60-card deck, to cast a spell on curve about 9 times in 10:
 * KARSTEN[mana value][colored pips of one color]. Mana value 6 stands for 6 or more.
 * "How Many Sources Do You Need to Consistently Cast Your Spells? A 2022 Update", TCGplayer.
 */
export const KARSTEN: Record<number, Record<number, number>> = {
  1: { 1: 14 },
  2: { 1: 13, 2: 21 },
  3: { 1: 12, 2: 18, 3: 23 },
  4: { 1: 10, 2: 16, 3: 21, 4: 24 },
  5: { 1: 9, 2: 15, 3: 19, 4: 23 },
  6: { 1: 9, 2: 14, 3: 18, 4: 22 },
};
/** The table is for 60-card decks; a 40-card deck needs fewer. */
export const KARSTEN_MIN_DECK = 56;

/** Sources needed for a spell of this mana value with this many pips of one color. */
export function sourcesNeeded(manaValue: number, pips: number): number | undefined {
  if (pips < 1) return undefined;
  const row = KARSTEN[Math.min(Math.max(manaValue, 1), 6)];
  const top = Math.max(...Object.keys(row).map(Number));
  return row[Math.min(pips, top)];
}

const front = (s: string) => s.split(' // ')[0];
const frontType = (c: CardInfo) => front(c.typeLine);
const isLand = (c: CardInfo) => /\bLand\b/.test(frontType(c));
/** A modal double-faced card with a land on the back, like Witch Enchanter // Witch-Blessed Meadow. */
export const landOnBack = (c: CardInfo) => !!c.mdfc && !isLand(c) && /\bLand\b/.test(c.typeLine.split(' // ')[1] ?? '');

/** Symbols of the front face's cost: "{1}{W}{W}" -> ["1", "W", "W"]. */
const symbols = (cost: string) => [...front(cost).matchAll(/\{([^}]+)\}/g)].map((m) => m[1]);
/** Mana value of the front face's cost alone (a split card's cmc adds both halves). X counts 0. */
function frontManaValue(cost: string) {
  let mv = 0;
  for (const s of symbols(cost)) mv += /^\d+$/.test(s) ? Number(s) : s === 'X' ? 0 : 1;
  return mv;
}

export interface CurveCard { qty: number; name: string; cost: string; creature: boolean }
export interface CurveBar { mv: number; creatures: number; other: number; cards: CurveCard[] }
export interface SourceLand { qty: number; name: string; how?: 'fetch' | 'back' }
export interface Need { name: string; cost: string; need: number }
export interface ColorSources { color: string; have: number; lands: SourceLand[]; needs: Need[] }
export interface DeckStats {
  cards: number;
  lands: number;
  /** Spells with a land on the back. */
  backLands: number;
  spells: number;
  /** Average mana value of spells; and with lands counted as 0. */
  avg: number;
  avgAll: number;
  /** Mana values 0 to 7, the last for 7 or more. */
  curve: CurveBar[];
  types: { name: string; n: number }[];
  /** Colors the spells ask for, WUBRG order. needs is most demanding first; empty for a deck under KARSTEN_MIN_DECK. */
  sources: ColorSources[];
}

/** Colors a land counts for: what it makes, or for a fetch land, what the deck's lands it can find make. */
function landColors(c: CardInfo, main: { qty: number; c: CardInfo }[]): Set<string> {
  const out = new Set((c.produces ?? '').split('').filter(Boolean));
  if (c.fetches?.length && !out.size) {
    for (const { c: t } of main) {
      if (t === c || !isLand(t)) continue;
      const line = frontType(t);
      const findable = c.fetches.some((f) => (f === 'basic' ? /\bBasic\b/.test(line) : new RegExp(`\\b${f}\\b`).test(line)));
      if (findable) for (const x of t.produces ?? '') out.add(x);
    }
  }
  return out;
}

export function deckStats(main: Entry[], cards: Cards): DeckStats {
  const known = main.map((e) => ({ qty: e.qty, name: e.name, c: cards[e.name] })).filter((x): x is { qty: number; name: string; c: CardInfo } => !!x.c);
  const total = main.reduce((s, e) => s + e.qty, 0);
  const lands = known.filter((x) => isLand(x.c));
  const spells = known.filter((x) => !isLand(x.c));
  const nSpells = spells.reduce((s, x) => s + x.qty, 0);
  const mvSum = spells.reduce((s, x) => s + x.qty * x.c.cmc, 0);

  const curve: CurveBar[] = Array.from({ length: 8 }, (_, mv) => ({ mv, creatures: 0, other: 0, cards: [] }));
  const types = new Map<string, number>();
  for (const x of spells) {
    const bar = curve[Math.min(Math.max(Math.round(x.c.cmc), 0), 7)];
    const creature = groupOf(x.c) === 'Creatures';
    if (creature) bar.creatures += x.qty; else bar.other += x.qty;
    bar.cards.push({ qty: x.qty, name: x.name, cost: x.c.manaCost, creature });
    types.set(groupOf(x.c), (types.get(groupOf(x.c)) ?? 0) + x.qty);
  }
  for (const b of curve) b.cards.sort((a, z) => Number(z.creature) - Number(a.creature) || a.name.localeCompare(z.name));
  const nLands = lands.reduce((s, x) => s + x.qty, 0);
  if (nLands) types.set('Lands', nLands);
  const ORDER = ['Creatures', 'Planeswalkers', 'Battles', 'Instants', 'Sorceries', 'Artifacts', 'Enchantments', 'Other', 'Lands'];

  const sourceCards = known.filter((x) => isLand(x.c) || landOnBack(x.c));
  const sources: ColorSources[] = [];
  for (const color of COLORS) {
    const needs: Need[] = [];
    const seen = new Set<string>();
    for (const x of spells) {
      const syms = symbols(x.c.manaCost);
      const pips = syms.filter((s) => s === color).length;
      if (!pips || seen.has(x.name)) continue;
      seen.add(x.name);
      const need = total >= KARSTEN_MIN_DECK ? sourcesNeeded(frontManaValue(x.c.manaCost), pips) : undefined;
      if (need !== undefined) needs.push({ name: x.name, cost: x.c.manaCost, need });
    }
    // A color the spells only ask for through hybrid or Phyrexian mana, or not at all, gets no row.
    if (!seen.size) continue;
    needs.sort((a, b) => b.need - a.need || a.name.localeCompare(b.name));
    const landsFor: SourceLand[] = [];
    for (const x of sourceCards) {
      if (!landColors(x.c, known).has(color)) continue;
      landsFor.push({ qty: x.qty, name: x.name, ...(landOnBack(x.c) ? { how: 'back' as const } : x.c.fetches && !x.c.produces ? { how: 'fetch' as const } : {}) });
    }
    landsFor.sort((a, b) => b.qty - a.qty || a.name.localeCompare(b.name));
    sources.push({ color, have: landsFor.reduce((s, l) => s + l.qty, 0), lands: landsFor, needs });
  }

  return {
    cards: total,
    lands: nLands,
    backLands: spells.filter((x) => landOnBack(x.c)).reduce((s, x) => s + x.qty, 0),
    spells: nSpells,
    avg: nSpells ? mvSum / nSpells : 0,
    avgAll: total ? mvSum / total : 0,
    curve,
    types: ORDER.filter((t) => types.has(t)).map((name) => ({ name, n: types.get(name)! })),
    sources,
  };
}
