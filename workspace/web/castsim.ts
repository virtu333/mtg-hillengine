import type { CardInfo, Entry } from './types.ts';
import { landColors, landOnBack } from './deckstats.ts';

type Cards = Record<string, CardInfo>;

/**
 * Our own check beside Karsten's tables: play out this exact deck many times and count how often each spell
 * could be cast on curve. Same definition as Karsten's 2022 article, without his tables' assumptions about
 * land count or his +1 for gold cards: on the play, his London mulligan rule, and given at least M lands by
 * turn M, how often can M of those lands pay the spell's colored pips? A dual land pays one pip of either
 * color; a fetch land counts as any land it can find; a card with a land on the back counts as a land.
 * On turn one only untapped lands count. Target: 89 + M percent (90% for one-drops ... 96% at seven).
 */
export interface CastChance { name: string; mv: number; chance: number; target: number; games: number }

interface Land { colors: string[]; tapped: boolean }
type Slot = Land | null;


/** Pips that need a colored source: "W" -> ["W"]; hybrid "W/U" -> ["W", "U"]. Generic, Phyrexian and X pay with anything. */
function colorPips(cost: string): string[][] {
  const out: string[][] = [];
  for (const m of cost.split(' // ')[0].matchAll(/\{([^}]+)\}/g)) {
    const parts = m[1].split('/');
    if (parts.includes('P') || parts.some((p) => /^\d+$/.test(p))) continue;
    const colors = parts.filter((p) => 'WUBRG'.includes(p) && p.length === 1);
    if (colors.length === parts.length && colors.length) out.push(colors);
  }
  return out;
}
const manaValue = (cost: string) => {
  let mv = 0;
  for (const m of cost.split(' // ')[0].matchAll(/\{([^}]+)\}/g)) mv += /^\d+$/.test(m[1]) ? Number(m[1]) : m[1] === 'X' ? 0 : 1;
  return mv;
};

/** Can `lands` (up to n of them) pay `pips`, one pip per land? Bipartite matching by augmenting paths. */
function canPay(pips: string[][], lands: Land[]): boolean {
  const owner = new Array<number>(lands.length).fill(-1);
  const tryPip = (i: number, seen: boolean[]): boolean => {
    for (let j = 0; j < lands.length; j++) {
      if (seen[j] || !pips[i].some((c) => lands[j].colors.includes(c))) continue;
      seen[j] = true;
      if (owner[j] < 0 || tryPip(owner[j], seen)) { owner[j] = i; return true; }
    }
    return false;
  };
  for (let i = 0; i < pips.length; i++) if (!tryPip(i, new Array(lands.length).fill(false))) return false;
  return true;
}

/** A small seeded generator, so the same deck shows the same numbers. */
function rng(seed: number) {
  let s = seed >>> 0;
  return () => { s = (s + 0x6D2B79F5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}

export function castChances(main: Entry[], cards: Cards, { games = 10000, seed = 1 } = {}): CastChance[] {
  const known = main.map((e) => ({ qty: e.qty, name: e.name, c: cards[e.name] })).filter((x) => !!x.c) as { qty: number; name: string; c: CardInfo }[];
  const isLand = (c: CardInfo) => /\bLand\b/.test(c.typeLine.split(' // ')[0]);
  const deck: Slot[] = [];
  for (const x of known) {
    const land = isLand(x.c) || landOnBack(x.c);
    for (let i = 0; i < x.qty; i++) deck.push(land ? { colors: [...landColors(x.c, known)], tapped: !!x.c.tapped } : null);
  }
  // Cards we don't know count as spells.
  const unknown = main.reduce((s, e) => s + e.qty, 0) - deck.length;
  for (let i = 0; i < unknown; i++) deck.push(null);
  if (deck.length < 7) return [];

  const out: CastChance[] = [];
  for (const x of known) {
    if (isLand(x.c)) continue;
    const pips = colorPips(x.c.manaCost);
    if (!pips.length) continue;
    const mv = Math.max(manaValue(x.c.manaCost), 1);
    const helps = (s: Slot) => !!s && pips.some((p) => p.some((c) => s.colors.includes(c)));
    const rand = rng(seed);
    let ok = 0, counted = 0;
    const d = deck.slice();
    const draws = Math.min(7 + mv - 1, d.length);
    for (let g = 0; g < games; g++) {
      let keptLands: Land[] = [];
      for (let size = 7; size >= 4; size--) {
        // Shuffle just the cards that can be seen: the seven, then the draws (bottomed cards are never reached).
        for (let i = 0; i < draws; i++) { const j = i + Math.floor(rand() * (d.length - i)); const t = d[i]; d[i] = d[j]; d[j] = t; }
        const lands: Land[] = [];
        let spells = 0;
        for (let i = 0; i < 7; i++) { const s = d[i]; if (s) lands.push(s); else spells++; }
        const nBottom = 7 - size;
        // Karsten's bottoming: 6 cards: a spell if 3+ spells, else a land. 5: two spells if 4+, a spell and a land
        // if 3, else two lands. 4: aim for three lands and a spell. Off-color lands go first.
        let bottomLands = 0;
        if (nBottom === 1) bottomLands = spells >= 3 ? 0 : 1;
        else if (nBottom === 2) bottomLands = spells >= 4 ? 0 : spells === 3 ? 1 : 2;
        else if (nBottom === 3) bottomLands = lands.length - Math.max(Math.min(3, lands.length), 4 - spells);
        bottomLands = Math.max(0, Math.min(bottomLands, lands.length, nBottom));
        if (bottomLands) lands.sort((a, b) => Number(helps(a)) - Number(helps(b)));
        keptLands = bottomLands ? lands.slice(bottomLands) : lands;
        const n = keptLands.length;
        // Mulligan 0, 1, 6 or 7 lands in seven; 0, 1, 5 or 6 in six; 0, 1 or 5 in five; keep any four.
        if (size === 4 || (n >= 2 && n <= (size === 7 ? 5 : 4))) break;
      }
      // On the play: turn M has drawn M - 1 more cards.
      const lands = keptLands.slice();
      for (let i = 7; i < draws; i++) { const s = d[i]; if (s) lands.push(s); }
      if (lands.length < mv) continue;
      counted++;
      if (canPay(pips, mv === 1 ? lands.filter((l) => !l.tapped) : lands)) ok++;
    }
    out.push({ name: x.name, mv, chance: counted ? ok / counted : 0, target: (89 + Math.min(mv, 7)) / 100, games: counted });
  }
  return out;
}
