/**
 * Sideboard guides that compile. A branch says what comes in and out for one matchup and side;
 * the compiler checks it against the registered 75 and computes swaps between branches.
 */
import { cardKey } from './cards.ts';
import { count, type DeckLists, type Entry } from './decklist.ts';
import type { Issue } from './legality.ts';

export type Side = 'play' | 'draw' | 'either';

export interface GuideBranch {
  id: string;
  /** Opponent archetype name, or "unknown" for the unknown-opponent plan. */
  opponent: string;
  side: Side;
  /** Optional extra condition, e.g. "saw Glissa". Two branches with the same condition must not overlap. */
  condition?: string;
  ins: Entry[];
  outs: Entry[];
  note?: string;
}

export interface BranchResult { branchId: string; issues: Issue[]; deck: Entry[]; size: number; side: Entry[]; sideSize: number }

/** Deck size bounds for a format. maxSide null means no sideboard cap (Limited). */
export interface GuideBounds { minMain: number; maxSide: number | null }
export interface GuideResult { issues: Issue[]; branches: BranchResult[]; ok: boolean }

const qtyMap = (es: Entry[]) => {
  const m = new Map<string, Entry>();
  for (const e of es) {
    const k = cardKey(e.name);
    const cur = m.get(k);
    if (cur) cur.qty += e.qty; else m.set(k, { name: e.name, qty: e.qty });
  }
  return m;
};

/** The sideboard after applying a branch's swaps: what came in leaves it, what went out joins it. */
export function sideAfter(lists: DeckLists, b: Pick<GuideBranch, 'ins' | 'outs'>): Entry[] {
  return applyBranch({ main: lists.side, side: [] }, { ins: b.outs, outs: b.ins });
}

/** The main deck after applying a branch's swaps. Counts never go below zero. */
export function applyBranch(lists: DeckLists, b: Pick<GuideBranch, 'ins' | 'outs'>): Entry[] {
  const m = qtyMap(lists.main.map((e) => ({ ...e })));
  for (const o of b.outs) {
    const cur = m.get(cardKey(o.name));
    if (cur) cur.qty = Math.max(0, cur.qty - o.qty);
  }
  for (const i of b.ins) {
    const cur = m.get(cardKey(i.name));
    if (cur) cur.qty += i.qty; else m.set(cardKey(i.name), { name: i.name, qty: i.qty });
  }
  return [...m.values()].filter((e) => e.qty > 0);
}

const sidesOverlap = (a: Side, b: Side) => a === 'either' || b === 'either' || a === b;

export function compileGuide(lists: DeckLists, branches: GuideBranch[], bounds: GuideBounds | number = { minMain: 60, maxSide: 15 }): GuideResult {
  // A bare number is the old minimum-main argument; keep the Constructed sideboard cap with it.
  const { minMain, maxSide } = typeof bounds === 'number' ? { minMain: bounds, maxSide: 15 } : bounds;
  const issues: Issue[] = [];
  const main = qtyMap(lists.main);
  const side = qtyMap(lists.side);
  const label = (b: GuideBranch) => `${b.opponent === 'unknown' ? 'Unknown opponent' : 'vs ' + b.opponent}${b.side === 'either' ? '' : ' on the ' + b.side}${b.condition ? ` (${b.condition})` : ''}`;

  if (!branches.some((b) => b.opponent.trim().toLowerCase() === 'unknown')) {
    issues.push({ level: 'error', message: 'Every guide needs a branch for an unknown opponent.' });
  }
  for (let i = 0; i < branches.length; i++) {
    for (let j = i + 1; j < branches.length; j++) {
      const a = branches[i], b = branches[j];
      if (a.opponent.trim().toLowerCase() === b.opponent.trim().toLowerCase()
        && (a.condition ?? '').trim().toLowerCase() === (b.condition ?? '').trim().toLowerCase()
        && sidesOverlap(a.side, b.side)) {
        issues.push({ level: 'error', message: `"${label(a)}" and "${label(b)}" cover the same games. Make the side or condition differ.` });
      }
    }
  }
  // A conditional branch needs a plain fallback for the same opponent.
  for (const b of branches) {
    if (!b.condition?.trim()) continue;
    const plain = branches.filter((o) => o !== b && o.opponent.trim().toLowerCase() === b.opponent.trim().toLowerCase() && !o.condition?.trim());
    const covered = (s: 'play' | 'draw') => plain.some((o) => o.side === 'either' || o.side === s);
    const fallback = b.side === 'either' ? covered('play') && covered('draw') : covered(b.side);
    if (!fallback) issues.push({ level: 'error', message: `"${label(b)}" has no fallback for when the condition isn't met.` });
  }

  const results: BranchResult[] = branches.map((b) => {
    const bi: Issue[] = [];
    for (const [k, o] of qtyMap(b.outs)) {
      const have = main.get(k)?.qty ?? 0;
      if (have === 0) bi.push({ level: 'error', message: `Takes out ${o.name}, which isn't in the main deck.`, card: o.name });
      else if (o.qty > have) bi.push({ level: 'error', message: `Takes out ${o.qty} ${o.name}; the main deck has ${have}.`, card: o.name });
    }
    for (const [k, i] of qtyMap(b.ins)) {
      const have = side.get(k)?.qty ?? 0;
      if (have === 0) bi.push({ level: 'error', message: `Brings in ${i.name}, which isn't in the sideboard.`, card: i.name });
      else if (i.qty > have) bi.push({ level: 'error', message: `Brings in ${i.qty} ${i.name}; the sideboard has ${have}.`, card: i.name });
    }
    const deck = applyBranch(lists, b);
    const rest = sideAfter(lists, b);
    const size = count(deck), sideSize = count(rest);
    if (size < minMain) bi.push({ level: 'error', message: `Leaves ${size} cards in the deck; the minimum is ${minMain}.` });
    if (maxSide !== null && sideSize > maxSide) {
      const over = sideSize - maxSide;
      bi.push({ level: 'error', message: `Leaves ${sideSize} cards in the sideboard; the limit is ${maxSide}. Bring in ${over} more or take out ${over} fewer.` });
    }
    const nIn = count(b.ins), nOut = count(b.outs);
    if (nIn !== nOut) bi.push({ level: 'warning', message: `Brings in ${nIn} and takes out ${nOut}; the deck is ${size} and the sideboard ${sideSize}.` });
    return { branchId: b.id, issues: bi, deck, size, side: rest, sideSize };
  });

  const ok = !issues.some((i) => i.level === 'error') && results.every((r) => !r.issues.some((i) => i.level === 'error'));
  return { issues, branches: results, ok };
}

/** Swaps to go from the deck of one branch (e.g. game 2's) straight to another's (game 3's). */
export function transition(lists: DeckLists, from: Pick<GuideBranch, 'ins' | 'outs'> | null, to: Pick<GuideBranch, 'ins' | 'outs'>): { ins: Entry[]; outs: Entry[] } {
  const a = qtyMap(from ? applyBranch(lists, from) : lists.main);
  const b = qtyMap(applyBranch(lists, to));
  const ins: Entry[] = [], outs: Entry[] = [];
  for (const k of new Set([...a.keys(), ...b.keys()])) {
    const qa = a.get(k)?.qty ?? 0, qb = b.get(k)?.qty ?? 0;
    const name = (b.get(k) ?? a.get(k))!.name;
    if (qb > qa) ins.push({ name, qty: qb - qa });
    if (qa > qb) outs.push({ name, qty: qa - qb });
  }
  return { ins, outs };
}
