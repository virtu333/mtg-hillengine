/**
 * MTGO decklists and shares from the Videre Project, for the format's meta decks: shares when
 * MTGGoldfish can't be read, a list for a new archetype, and a newer list for a deck already here.
 * Everything here is pure or only reads; app.ts writes the changes.
 */
import { BASIC_LANDS } from '../shared/cards.ts';
import { count, type DeckLists, type Entry } from '../shared/decklist.ts';
import { matchName, videreRows, type MetaName, type VidereRow } from '../shared/metagame.ts';
import type { Deck, DeckVersion, Id } from '../shared/model.ts';
import { ADD_SHARE, MAX_ADDS } from './meta.ts';
import type { VidereCache } from './metagame.ts';

/** A list is picked from this many days of results. */
export const LIST_DAYS = 14;
/** A meta deck's list is this old before a newer one is offered: there is a new Challenge every day. */
export const NEWER_AFTER_DAYS = 7;
/** Two lists sharing this much of their main deck, basic lands aside, are the same deck under two names. */
const SAME_DECK = 0.75;

export interface MtgoList extends DeckLists {
  /** Videre's id for the decklist. */
  id: number;
  player: string;
  event: string;
  /** YYYY-MM-DD */
  date: string;
  /** Place in the event; a league has none. */
  rank?: number;
  record?: string;
}

/** The last 30 days' shares, by archetype. */
export const mtgoShares = async (videre: VidereCache, format: string): Promise<VidereRow[]> => videreRows(await videre.get(`/metagame/${format}?limit=500`));

const entries = (cards: unknown): Entry[] => {
  const n = new Map<string, number>();
  for (const c of Array.isArray(cards) ? cards : []) {
    if (typeof c?.name !== 'string' || !Number.isInteger(c.quantity) || c.quantity <= 0) continue;
    // Each printing is its own line; the deck has one.
    n.set(c.name, (n.get(c.name) ?? 0) + c.quantity);
  }
  return [...n].map(([name, qty]) => ({ name, qty }));
};

/** The archetype's lists since a day (YYYY-MM-DD): the best finish in an event first, then the newest, leagues last. */
export async function mtgoLists(videre: VidereCache, format: string, archetype: string, since: string): Promise<MtgoList[]> {
  const q = `archetype=${encodeURIComponent(archetype)}&min_date=${since}&limit=500`;
  const [decks, standings] = await Promise.all([videre.get(`/decks/${format}?${q}`), videre.get(`/standings/${format}?${q}`)]) as { data?: any[] }[];
  const places = new Map((Array.isArray(standings?.data) ? standings.data : []).map((s) => [s.deck_id, s]));
  return (Array.isArray(decks?.data) ? decks.data : [])
    // The archetype filter could match more loosely than by the whole name.
    .filter((d) => typeof d?.id === 'number' && d.archetype === archetype)
    .map((d): MtgoList => {
      const s = places.get(d.id);
      return {
        id: d.id, player: String(d.player ?? ''), event: String(d.event_name ?? 'MTGO'), date: String(d.date ?? '').slice(0, 10),
        ...(Number.isInteger(s?.rank) && s.rank > 0 ? { rank: s.rank } : {}), ...(typeof s?.record === 'string' ? { record: s.record.replace(/-0$/, '') } : {}),
        main: entries(d.mainboard), side: entries(d.sideboard),
      };
    })
    .sort((a, b) => (a.rank ?? 1e6) - (b.rank ?? 1e6) || b.date.localeCompare(a.date) || b.id - a.id);
}

/** "MTGO list: 4th in Modern Challenge 32, 2026-12-24, Mikol_ (6-2)." The words version notes start with. */
export const MTGO_NOTE = 'MTGO list: ';
export const mtgoNote = (l: MtgoList) => `${MTGO_NOTE}${l.rank ? `${nth(l.rank)} in ` : ''}${l.event}, ${l.date}, ${l.player}${l.record ? ` (${l.record})` : ''}.`;
const nth = (n: number) => `${n}${n % 100 > 10 && n % 100 < 14 ? 'th' : ['th', 'st', 'nd', 'rd'][n % 10] ?? 'th'}`;

/** How much of a main deck another one also plays, counting copies and leaving out basic lands. */
const overlap = (a: Entry[], b: Entry[]) => {
  const own = a.filter((e) => !BASIC_LANDS.has(e.name));
  const n = new Map(b.map((e) => [e.name, e.qty]));
  return own.reduce((k, e) => k + Math.min(e.qty, n.get(e.name) ?? 0), 0) / Math.max(1, count(own));
};
/** The deck whose main is nearly this list, if there is one: a new name for it isn't a new deck. */
export const sameDeckAs = (list: DeckLists, decks: { name: string; main: Entry[] }[]) => decks.find((d) => overlap(list.main, d.main) >= SAME_DECK)?.name;

/** Shares by deck, and the archetypes big enough to add. A deck MTGO doesn't name keeps the share it had. */
export function planMtgo(decks: Deck[], format: string, rows: VidereRow[], names: MetaName[]): { shares: Map<Id, number>; adds: VidereRow[] } {
  const live = decks.filter((d) => d.format === format && !d.archived);
  const byKey = new Map(names.filter((n) => n.format === format).map((n) => [n.id, n]));
  const shares = new Map<Id, number>();
  const adds: VidereRow[] = [];
  for (const r of rows) {
    const m = matchName(r.archetype, 'mtgo', format, live, byKey);
    if (m && 'deckId' in m) shares.set(m.deckId, (shares.get(m.deckId) ?? 0) + r.share);
    // Rows with no id are colors ("WU"), not archetypes.
    else if (!m && r.id !== null && r.share >= ADD_SHARE && adds.length < MAX_ADDS) adds.push(r);
  }
  for (const [id, s] of shares) shares.set(id, Math.round(s * 10_000) / 10_000);
  return { shares, adds };
}

/** Whether every list on the deck's own line came from a site: then a newer one simply follows it. */
export const untouched = (versions: DeckVersion[]) => versions.filter((v) => !v.variant).every((v) => v.notes.startsWith('Starting list: ') || v.notes.startsWith(MTGO_NOTE));
