/**
 * Mulligan practice. A hand record is one opening sequence: the sevens a player saw, in order,
 * each one mulliganed except possibly the last, and what they did with the last one.
 * London mulligan: every new hand is seven cards, and a kept hand puts one card on the bottom
 * for each mulligan taken before it.
 */
import { cardKey } from './cards.ts';
import { applyBranch, type GuideBranch } from './guide.ts';
import type { DeckLists, Entry } from './decklist.ts';

export type HandSource = 'dealt' | 'added' | 'game';

export interface HandAnswer { player: string; kept: boolean; why?: string; at: string }

export interface Hand {
  id: string;
  deckId: string;
  versionId: string;
  /** The opponent's deck name as the guide spells matchups, or "unknown" when blind. */
  opponent: string;
  side: 'play' | 'draw';
  /** 1 for game 1; 2 or 3 after sideboarding. */
  game: 1 | 2 | 3;
  /** Mulligans taken before the first seven recorded here. Hands added from games may start after some. */
  mulligans: number;
  /** Every seven seen, in order. All but the last were mulliganed. */
  seen: string[][];
  /** What happened to the last seven. */
  kept: boolean;
  /** Cards from the last seven put on the bottom when it was kept. */
  bottom: string[];
  source: HandSource;
  /** The game's result, when the hand was played out. */
  won?: boolean;
  note: string;
  tags: string[];
  /** Shown as an example in the deck's sideboard guide, under the matching matchup. */
  inGuide?: boolean;
  /** Teammates are asked whether they would keep the last seven. */
  asked?: boolean;
  answers?: HandAnswer[];
  player?: string;
  /** From the game table: the player chose to write notes on it later. Cleared once it has a note. */
  later?: boolean;
  createdAt: string;
  updatedAt: string;
}

/**
 * A player's opening hand as the game table saw it (source "game"). It waits here until its match
 * is filed complete, so a hand never shows in the workspace while the game is still on.
 */
export interface TableHand {
  id: string;
  /** The engine's record id up to the seed: game code and generation, as for game notes. */
  key: string;
  game: number;
  player: string;
  /** Mulligans taken before the first seven recorded, when the table started watching late. */
  mulligans: number;
  /** The sevens seen, in order; empty until the hand is kept. */
  seen: string[][];
  bottom: string[];
  note: string;
  later?: boolean;
  dismissed?: boolean;
  /** The hand record once filed. */
  handId?: string;
  createdAt: string;
  updatedAt: string;
}

/**
 * The list's spelling of a card name the game used. Games can name a two-faced card by its
 * front face alone; lists name both faces.
 */
export function listName(name: string, pool: Pick<Entry, 'name'>[]): string {
  const k = name.trim().toLowerCase();
  const exact = pool.find((e) => e.name.toLowerCase() === k);
  if (exact) return exact.name;
  return pool.find((e) => e.name.split(' // ')[0].trim().toLowerCase() === k)?.name ?? name.trim();
}

export const MAX_MULLIGANS = 6;
export const SUGGESTED_TAGS = ['Close call', 'One land', 'No early play', 'Greedy', 'Snap keep'];

/** Cards kept after the last seven: seven less one per mulligan taken before it. */
export function keptSize(h: Pick<Hand, 'mulligans' | 'seen'>): number {
  return Math.max(0, 7 - (h.mulligans + h.seen.length - 1));
}

/** Each keep-or-mulligan decision in a record, with how many mulligans came before it. */
export function decisionsOf(h: Pick<Hand, 'mulligans' | 'seen' | 'kept'>): { cards: string[]; mulligans: number; kept: boolean }[] {
  return h.seen.map((cards, i) => ({ cards, mulligans: h.mulligans + i, kept: i === h.seen.length - 1 ? h.kept : false }));
}

const isUnknown = (opponent: string) => !opponent.trim() || opponent.trim().toLowerCase() === 'unknown';
export const sameOpponent = (a: string, b: string) => (isUnknown(a) && isUnknown(b)) || a.trim().toLowerCase() === b.trim().toLowerCase();

/**
 * The guide branch that applies to a game: the opponent's plan for this side, else its plan for
 * either side. Conditional branches are left out: a dealt hand can't know the condition.
 */
export function branchFor(branches: GuideBranch[], opponent: string, side: 'play' | 'draw'): GuideBranch | undefined {
  const mine = branches.filter((b) => !b.condition?.trim() && sameOpponent(b.opponent, opponent));
  return mine.find((b) => b.side === side) ?? mine.find((b) => b.side === 'either');
}

/** Whether a hand shows under a guide branch: same opponent, and the branch covers the hand's side. */
export function handFitsBranch(h: Pick<Hand, 'opponent' | 'side'>, b: Pick<GuideBranch, 'opponent' | 'side'>): boolean {
  return sameOpponent(h.opponent, b.opponent) && (b.side === 'either' || b.side === h.side);
}

/** The 60 a game is played with: the main deck, after the branch's swaps from game 2 on. */
export function deckForGame(lists: DeckLists, branch: GuideBranch | undefined, game: number): Entry[] {
  return game > 1 && branch ? applyBranch(lists, branch) : lists.main.map((e) => ({ ...e }));
}

/** Expand a list into one name per card. */
export const cardsOf = (es: Entry[]): string[] => es.flatMap((e) => Array.from({ length: e.qty }, () => e.name));

/** Seven cards from a shuffled copy of the deck (Fisher-Yates with the given random source). */
export function dealSeven(deck: string[], random: () => number = Math.random): string[] {
  const d = deck.slice();
  for (let i = d.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [d[i], d[j]] = [d[j], d[i]];
  }
  return d.slice(0, 7);
}

/** Cards a seven holds more copies of than the pool has, as "2 Opt" style messages. Empty when it fits. */
export function overPool(seven: string[], pool: Entry[]): string[] {
  const have = new Map<string, number>();
  for (const e of pool) have.set(cardKey(e.name), (have.get(cardKey(e.name)) ?? 0) + e.qty);
  const want = new Map<string, { name: string; n: number }>();
  for (const n of seven) { const k = cardKey(n); const cur = want.get(k); if (cur) cur.n++; else want.set(k, { name: n, n: 1 }); }
  return [...want.entries()].filter(([k, w]) => w.n > (have.get(k) ?? 0)).map(([k, w]) => (have.get(k) ? `${w.n} ${w.name} (the list has ${have.get(k)})` : w.name));
}

/** Cards in a hand that a deck doesn't have, e.g. a guide example that predates a plan change. */
export function missingFrom(cards: string[], deck: Entry[]): string[] {
  return [...new Set(overPool(cards, deck).map((m) => m.replace(/^\d+ /, '').replace(/ \(the list has \d+\)$/, '')))];
}

/** hands: records; openers: opening sevens among them, kept: how many of those were kept; won of results: kept hands with a result. */
export interface HandStatRow { label: string; hands: number; openers: number; kept: number; results: number; won: number }
export interface HandStats { byLands: HandStatRow[]; byOpponent: HandStatRow[] }

const LAND_ROWS: [number, number, string][] = [[0, 1, '0 or 1'], [2, 2, '2'], [3, 3, '3'], [4, 4, '4'], [5, 7, '5 or more']];

/**
 * Keep rates and results. By lands: every opening seven (no mulligan before it), by how many
 * lands it held. By opponent: every record, with its opening seven's decision. Won counts only
 * kept hands with a recorded result.
 */
export function handStats(hands: Hand[], isLand: (name: string) => boolean): HandStats {
  const openers = hands.flatMap((h) => decisionsOf(h).filter((d) => d.mulligans === 0).map((d) => ({ h, d })));
  const tally = (label: string, xs: { h: Hand; d: { kept: boolean } }[]): HandStatRow => {
    const kept = xs.filter((x) => x.d.kept);
    const res = kept.filter((x) => x.h.won !== undefined && x.h.seen.length === 1);
    return { label, hands: xs.length, openers: xs.length, kept: kept.length, results: res.length, won: res.filter((x) => x.h.won).length };
  };
  const byLands = LAND_ROWS.map(([lo, hi, label]) => tally(label, openers.filter(({ d }) => { const n = d.cards.filter(isLand).length; return n >= lo && n <= hi; })));
  const names = new Map<string, string>();
  for (const h of hands) { const k = isUnknown(h.opponent) ? 'unknown' : h.opponent.trim().toLowerCase(); if (!names.has(k)) names.set(k, isUnknown(h.opponent) ? 'Unknown' : h.opponent.trim()); }
  const byOpponent = [...names.entries()]
    .sort(([a, x], [b, y]) => (a === 'unknown' ? 1 : 0) - (b === 'unknown' ? 1 : 0) || x.localeCompare(y))
    .map(([k, label]) => {
      const mine = hands.filter((h) => (isUnknown(h.opponent) ? 'unknown' : h.opponent.trim().toLowerCase()) === k);
      const row = tally(label, openers.filter((o) => mine.includes(o.h)));
      // Results by opponent count every kept hand, at any size.
      const res = mine.filter((h) => h.kept && h.won !== undefined);
      return { ...row, hands: mine.length, results: res.length, won: res.filter((h) => h.won).length };
    });
  return { byLands, byOpponent };
}
