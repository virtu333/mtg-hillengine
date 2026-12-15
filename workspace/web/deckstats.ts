import type { CardInfo, Entry } from './types.ts';
import { groupOf } from './decklist.tsx';

type Cards = Record<string, CardInfo>;
export const COLORS = ['W', 'U', 'B', 'R', 'G'] as const;
export const COLOR_NAMES: Record<string, string> = { W: 'White', U: 'Blue', B: 'Black', R: 'Red', G: 'Green' };

/**
 * Colored sources Frank Karsten suggests to cast a spell on curve: "How Many Sources Do You Need to Consistently
 * Cast Your Spells? A 2022 Update" (TCGplayer, updated 2025). Keyed "mana value:pips of one color".
 * KARSTEN_60 gives 60-card decks with 20, 25 and 30 lands (interpolate between); KARSTEN_40 gives 40-card decks.
 */
export const KARSTEN_60: Record<string, [number, number, number]> = {
  '1:1': [12, 14, 15], '2:1': [11, 13, 14], '3:1': [10, 12, 13], '4:1': [9, 10, 12], '5:1': [8, 9, 11], '6:1': [7, 9, 10],
  '2:2': [18, 21, 23], '3:2': [15, 18, 21], '4:2': [13, 16, 19], '5:2': [12, 15, 17], '6:2': [11, 13, 16], '7:2': [10, 12, 15],
  '3:3': [19, 23, 27], '4:3': [17, 21, 24], '5:3': [15, 19, 22], '6:3': [14, 17, 20], '7:3': [12, 16, 19],
  '4:4': [20, 24, 29], '5:4': [18, 22, 26],
};
export const KARSTEN_40: Record<string, number> = {
  '1:1': 9, '2:1': 9, '3:1': 8, '4:1': 7, '5:1': 6, '6:1': 6,
  '2:2': 14, '3:2': 12, '4:2': 11, '5:2': 10, '6:2': 9, '7:2': 8,
  '3:3': 16, '4:3': 14, '5:3': 13, '6:3': 11, '7:3': 10,
  '4:4': 17, '5:4': 15,
};

/** The table entry for a cost, or the nearest one that asks no less: a lower mana value with the same pips. */
function tableKey(table: Record<string, unknown>, manaValue: number, pips: number): string | undefined {
  for (let p = Math.min(pips, 4); p >= 1; p--) {
    for (let m = Math.min(Math.max(manaValue, p), 7); m >= p; m--) if (`${m}:${p}` in table) return `${m}:${p}`;
  }
  return undefined;
}

/**
 * Sources needed for a spell of this mana value with this many pips of one color, in a deck of this size with
 * this many lands. Undefined for deck sizes the tables don't cover (they cover 40 and 60).
 */
export function sourcesNeeded(manaValue: number, pips: number, deckSize = 60, lands = 25): number | undefined {
  if (pips < 1) return undefined;
  if (deckSize >= 56 && deckSize <= 64) {
    const k = tableKey(KARSTEN_60, manaValue, pips);
    if (!k) return undefined;
    const [a, b, c] = KARSTEN_60[k];
    const l = Math.min(Math.max(lands, 20), 30);
    return Math.round(l <= 25 ? a + (b - a) * (l - 20) / 5 : b + (c - b) * (l - 25) / 5);
  }
  if (deckSize >= 38 && deckSize <= 42) {
    const k = tableKey(KARSTEN_40, manaValue, pips);
    return k ? KARSTEN_40[k] : undefined;
  }
  return undefined;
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
/** A card counted as a source. weight is 1, or less for a partial source (see sourceWeight). */
export interface SourceLand { qty: number; name: string; weight: number; tapped: boolean; how?: 'fetch' | 'back' }
export interface Need {
  name: string; cost: string; need: number;
  /** A one-drop: only lands that enter untapped count. */
  untapped?: boolean;
  /** Pips of more than one color: Karsten adds one to each color's need. */
  gold?: boolean;
  /** Sources this need counts (untapped ones for a one-drop), and need minus that. */
  have: number; short: number;
}
export interface ColorSources {
  color: string;
  /** Sources of the color, partial sources counted by weight; and those that enter untapped. */
  have: number; untapped: number;
  lands: SourceLand[];
  /** Most demanding first: biggest shortfall, then biggest need. Empty for deck sizes the tables don't cover. */
  needs: Need[];
}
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
  /** Colors the spells ask for, WUBRG order. */
  sources: ColorSources[];
}

/** Colors a land can make: what it makes, or for a fetch land, what the deck's lands it can find make. */
export function landColors(c: CardInfo, main: { c: CardInfo }[]): Set<string> {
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

/**
 * How much of a source a card is, following Karsten: a land with a spell on the front counts 0.8 (1 if mythic);
 * a fetch that finds only basics counts 2/3 in a deck that needs three or more colors, since it makes you choose.
 */
function sourceWeight(c: CardInfo, colorsNeeded: number): number {
  if (landOnBack(c)) return c.mythic ? 1 : 0.8;
  if (c.fetches?.length && c.fetches.every((f) => f === 'basic') && colorsNeeded >= 3) return 2 / 3;
  return 1;
}

/** Lands for Karsten's land-count columns: lands, plus land/spell cards at 0.4 (0.75 if mythic). */
export const landCount = (main: { qty: number; c: CardInfo }[]) => main.reduce((s, x) => s + x.qty * (isLand(x.c) ? 1 : landOnBack(x.c) ? (x.c.mythic ? 0.75 : 0.4) : 0), 0);

const round1 = (n: number) => Math.round(n * 10) / 10;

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

  // Pips of each color per spell (front face; hybrid and Phyrexian pips don't count, as either color can pay).
  const pipsOf = (x: { c: CardInfo }) => {
    const n = new Map<string, number>();
    for (const sym of symbols(x.c.manaCost)) if (COLORS.includes(sym as never)) n.set(sym, (n.get(sym) ?? 0) + 1);
    return n;
  };
  const asked = COLORS.filter((color) => spells.some((x) => pipsOf(x).has(color)));
  const forLands = landCount(known);
  const sourceCards = known.filter((x) => isLand(x.c) || landOnBack(x.c));
  const sources: ColorSources[] = [];
  for (const color of asked) {
    const landsFor: SourceLand[] = [];
    for (const x of sourceCards) {
      if (!landColors(x.c, known).has(color)) continue;
      const how = landOnBack(x.c) ? 'back' as const : x.c.fetches && !x.c.produces ? 'fetch' as const : undefined;
      landsFor.push({ qty: x.qty, name: x.name, weight: sourceWeight(x.c, asked.length), tapped: !!x.c.tapped, ...(how ? { how } : {}) });
    }
    landsFor.sort((a, b) => b.qty * b.weight - a.qty * a.weight || a.name.localeCompare(b.name));
    const have = round1(landsFor.reduce((s, l) => s + l.qty * l.weight, 0));
    const untapped = round1(landsFor.filter((l) => !l.tapped).reduce((s, l) => s + l.qty * l.weight, 0));
    const needs: Need[] = [];
    for (const x of spells) {
      const pips = pipsOf(x);
      const p = pips.get(color);
      if (!p || needs.some((n) => n.name === x.name)) continue;
      const mv = frontManaValue(x.c.manaCost);
      const base = sourcesNeeded(mv, p, total, forLands);
      if (base === undefined) continue;
      const gold = pips.size > 1;
      const one = mv <= 1;
      const need = base + (gold ? 1 : 0);
      const h = one ? untapped : have;
      needs.push({ name: x.name, cost: x.c.manaCost, need, have: h, short: round1(need - h), ...(one ? { untapped: true } : {}), ...(gold ? { gold: true } : {}) });
    }
    needs.sort((a, b) => b.short - a.short || b.need - a.need || a.name.localeCompare(b.name));
    sources.push({ color, have, untapped, lands: landsFor, needs });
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
