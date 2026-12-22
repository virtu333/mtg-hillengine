/**
 * Tournaments: the shared event list, who is going, who is qualified, and what the team tested
 * for each one.
 *
 * Big North American events are seeded from the official announcements (EVENT_SEED). Everything
 * else (RCQs, store events, Arena and MTGO qualifiers) is added by people, by hand or by pasting a
 * link or screenshot that the workspace reads with Claude (server/events.ts).
 */
import type { Deck, Id, Match, PinChange, Session } from './model.ts';
import { isFocus } from './model.ts';

export const EVENT_KINDS = ['national', 'local', 'arena', 'mtgo'] as const;
export type EventKind = (typeof EVENT_KINDS)[number];
export const KIND_LABEL: Record<EventKind, string> = { national: 'National', local: 'Local', arena: 'Arena', mtgo: 'MTGO' };

export const ENTRIES = ['open', 'invite', 'points'] as const;
export type Entry = (typeof ENTRIES)[number];
export const ENTRY_LABEL: Record<Entry, string> = { open: 'Open to anyone', invite: 'Needs an invite', points: 'Needs points or a play-in' };

export type Going = 'going' | 'maybe';

export interface EventResult {
  player: string;
  deckId?: Id;
  /** "7-2", "11-3-1": whatever the player writes. */
  record: string;
  /** "Day 2", "Top 32", "Dropped". */
  finish: string;
  notes: string;
}

export interface TourEvent {
  id: Id;
  name: string;
  /** First day, YYYY-MM-DD. */
  start: string;
  /** Last day, YYYY-MM-DD. Same as start for a one-day event. */
  end: string;
  /** Start time as written ("11:00 AM"), if known. */
  time?: string;
  kind: EventKind;
  /** A workspace format key (standard, pioneer, modern, limited), "other", or "" when not known yet. */
  format: string;
  /** City and venue for paper events. */
  place: string;
  entry: Entry;
  link?: string;
  /** One line, e.g. "Regional Championship". */
  notes: string;
  /** People's plans, by player name. */
  people: Record<string, Going>;
  /** The team is testing for it. Shows the plan on the list and on the event page. */
  target?: boolean;
  /** Start of the testing window. Unset: six weeks before the event. */
  testingFrom?: string;
  /** When lists should be locked. */
  listsDue?: string;
  results?: EventResult[];
  takeaways?: string;
  /** What the field looked like, pasted from coverage. */
  field?: string;
  addedBy?: string;
  /** Seeded events carry their seed key so the seed never adds them twice. */
  seedKey?: string;
  /** The seeded fields as last seeded. While they still match, a newer seed may update the event. */
  seedHash?: string;
  createdAt: string;
  updatedAt: string;
}

/** Someone is qualified for something, and which events that gets them into. */
export interface Qualification {
  id: Id;
  player: string;
  /** "Regional Championship, Standard". */
  what: string;
  /** "RCQ win, Nov 8". */
  how: string;
  /** The events it gets them into. */
  eventIds: Id[];
  createdAt: string;
}

/** Spend limits for reading links and screenshots. */
export interface ReadingSettings {
  id: 'eventReading';
  on: boolean;
  /** US dollars per calendar month (UTC). */
  monthlyCap: number;
  /** Reads per person per day (UTC). */
  perPersonDaily: number;
}
export const DEFAULT_READING: ReadingSettings = { id: 'eventReading', on: true, monthlyCap: 5, perPersonDaily: 10 };

/** One read, kept for the spend limits. */
export interface EventRead {
  id: Id;
  player: string;
  at: string;
  model: string;
  source: 'link' | 'image' | 'numbers';
  inputTokens: number;
  outputTokens: number;
  cost: number;
  ok: boolean;
}

/** What a read returns: a draft for the person to check. Empty strings where the source said nothing. */
export interface EventDraft {
  name: string;
  start: string;
  end: string;
  time: string;
  kind: EventKind | '';
  format: string;
  place: string;
  entry: Entry | '';
  link: string;
  notes: string;
}

/** US dollars per million tokens, input and output. Unknown models are priced as Opus. */
const PRICES: Record<string, [number, number]> = {
  'claude-opus-5-5': [4, 20], 'claude-sonnet-5-5': [2, 10], 'claude-haiku-5-5': [0.1, 0.5], 'claude-fable-5-2': [8, 40],
};
export function readCost(model: string, inputTokens: number, outputTokens: number): number {
  const [i, o] = PRICES[model] ?? PRICES['claude-opus-5-5'];
  return (inputTokens * i + outputTokens * o) / 1e6;
}

const DAY = 86_400_000;
export const addDays = (iso: string, n: number) => new Date(Date.parse(iso + 'T00:00:00Z') + n * DAY).toISOString().slice(0, 10);
export const daysBetween = (a: string, b: string) => Math.round((Date.parse(b + 'T00:00:00Z') - Date.parse(a + 'T00:00:00Z')) / DAY);
export const isDate = (s: unknown): s is string => typeof s === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(s) && !Number.isNaN(Date.parse(s + 'T00:00:00Z'));

/** The testing window: testingFrom (or six weeks before) to the day before the event. */
export function testingWindow(e: Pick<TourEvent, 'start' | 'testingFrom'>): { from: string; to: string } {
  const to = addDays(e.start, -1);
  const from = e.testingFrom && e.testingFrom <= to ? e.testingFrom : addDays(e.start, -42);
  return { from, to };
}

const words = (s: string) => new Set(s.toLowerCase().replace(/[^a-z0-9 ]/g, ' ').split(/\s+/).filter((w) => w.length > 2 && !['the', 'and', 'magic', 'mtg'].includes(w)));

/** Events that look like the same one: within a day, and sharing a word of name or place. */
export function similarEvents(events: TourEvent[], d: { name: string; start: string; place?: string }, skipId?: string): TourEvent[] {
  if (!isDate(d.start)) return [];
  const mine = words(`${d.name} ${d.place ?? ''}`);
  return events.filter((e) => {
    if (e.id === skipId || Math.abs(daysBetween(e.start, d.start)) > 1) return false;
    const theirs = words(`${e.name} ${e.place}`);
    return [...mine].some((w) => theirs.has(w));
  });
}

export interface FocusRow {
  deckId: Id;
  name: string;
  /** Days pinned inside the window, as [from, to] inclusive, up to today. */
  spans: [string, string][];
  /** Pinned now (the bar continues to the event). */
  now: boolean;
  games: number;
  wins: number;
  losses: number;
  draws: number;
}

export interface EventPlan {
  window: { from: string; to: string };
  rows: FocusRow[];
  changes: { at: string; by?: string; deck: string; focus: boolean }[];
  games: number;
  players: number;
}

/**
 * Which decks were focus decks during the window, from the pin history, and how they did.
 * A deck with no pin changes keeps its current state for the whole window. Games count from
 * complete matches in the event's format, not exploration, by the deck's side.
 */
export function eventPlan(
  e: Pick<TourEvent, 'start' | 'testingFrom' | 'format'>,
  input: { decks: Deck[]; pins: PinChange[]; matches: Match[]; sessions: Session[]; versionDeck: Map<Id, Id>; today: string; /** The team's day at a stored time. */ dayOf?: (iso: string) => string },
): EventPlan {
  const window = testingWindow(e);
  const until = input.today < window.to ? input.today : window.to;
  const decks = input.decks.filter((d) => d.format === e.format && !d.archived);
  const pins = input.pins.filter((p) => p.format === e.format).sort((a, b) => a.at.localeCompare(b.at));
  const sessions = new Map(input.sessions.map((s) => [s.id, s]));
  const day = input.dayOf ?? ((iso: string) => iso.slice(0, 10));

  const rows: FocusRow[] = [];
  for (const d of decks) {
    const mine = pins.filter((p) => p.deckId === d.id);
    // Focus state on each day of the window, from the pin changes.
    let state = mine.length ? (mine[0].baseline ? true : !mine[0].focus) : isFocus(d);
    let i = 0;
    const spans: [string, string][] = [];
    let open: string | undefined;
    // A deck can't be a focus deck before it existed.
    const born = day(d.createdAt);
    for (let t = born > window.from ? born : window.from; t <= until; t = addDays(t, 1)) {
      while (i < mine.length && day(mine[i].at) <= t) { state = mine[i].focus; i++; }
      if (state && !open) open = t;
      if (!state && open) { spans.push([open, addDays(t, -1)]); open = undefined; }
    }
    if (open) spans.push([open, until]);
    const now = isFocus(d);
    if (!spans.length && !(now && until < window.to)) continue;
    rows.push({ deckId: d.id, name: d.name, spans, now, games: 0, wins: 0, losses: 0, draws: 0 });
  }

  const byDeck = new Map(rows.map((r) => [r.deckId, r]));
  const players = new Set<string>();
  let games = 0;
  for (const m of input.matches) {
    if (!m.complete || (m.format && m.format !== e.format)) continue;
    const s = sessions.get(m.sessionId);
    const date = s?.date && isDate(s.date) ? s.date : day(m.createdAt);
    if (date < window.from || date > window.to) continue;
    games += m.games.length;
    for (const p of [m.aPlayer, m.bPlayer]) if (p) players.add(p);
    if ((m.modeOverride ?? s?.mode ?? 'exploration') === 'exploration') continue;
    const a = byDeck.get(input.versionDeck.get(m.aVersionId) ?? '');
    const bId = m.bDeckId ?? (m.bVersionId ? input.versionDeck.get(m.bVersionId) : undefined);
    const b = byDeck.get(bId ?? '');
    if (a && b && a === b) continue; // mirror
    for (const [row, side] of [[a, 'a'], [b, 'b']] as const) {
      if (!row) continue;
      for (const g of m.games) {
        row.games++;
        if (g.winner === 'draw') row.draws++;
        else if (g.winner === side) row.wins++;
        else if (g.winner) row.losses++;
      }
    }
  }
  rows.sort((x, y) => Number(y.now) - Number(x.now) || y.games - x.games || x.name.localeCompare(y.name));
  const names = new Map(input.decks.map((d) => [d.id, d.name]));
  const changes = pins
    .filter((p) => !p.baseline && day(p.at) >= window.from && day(p.at) <= window.to && names.has(p.deckId))
    .map((p) => ({ at: p.at, by: p.by, deck: names.get(p.deckId)!, focus: p.focus }));
  return { window, rows, changes, games, players: players.size };
}

/**
 * Big North American events, from the organisers' announcements (checked 2026-12-15).
 * RC main events need an invite; the convention around them is open.
 */
/** The variant a pilot's list for an event lives on: "St. Louis · Ana". Variant names stop at 40 characters. */
export function eventVariant(eventName: string, pilot: string): string {
  const short = eventName.replace(/^SCG CON\s+/i, '').replace(/^Magic Spotlight:?\s*/i, 'Spotlight ').trim();
  const tail = ` · ${pilot.trim()}`;
  return short.slice(0, Math.max(8, 40 - tail.length)).trim() + tail.slice(0, 40);
}

export const EVENT_SEED: Omit<TourEvent, 'id' | 'people' | 'createdAt' | 'updatedAt'>[] = [
  // Spotlight Series (open, two days) and Regional Championships in North America.
  { seedKey: 'scgcon-minneapolis-2027', name: 'Magic Spotlight: Star Trek', start: '2027-01-09', end: '2027-01-10', time: '9:00 AM', kind: 'national', format: 'limited', place: 'SCG CON, Minneapolis, MN', entry: 'open', notes: 'Sealed, then two drafts on day 2. $100. Top 8 get Pro Tour invites.', link: 'https://scgcon.starcitygames.com/event/scg-con-minneapolis-2027/' },
  { seedKey: 'scgcon-st-louis-2027', name: 'SCG CON St. Louis', start: '2027-01-22', end: '2027-01-24', kind: 'national', format: 'standard', place: 'America’s Center, St. Louis, MO', entry: 'invite', notes: 'Regional Championship. Top finishers are invited to the Pro Tour at MagicCon: Tokyo.', link: 'https://scgcon.starcitygames.com/event/scg-con-st-louis-2027/', target: true },
  { seedKey: 'f2f-toronto-2027-01', name: 'F2F Tour Toronto', start: '2027-01-23', end: '2027-01-24', kind: 'national', format: '', place: 'Toronto, ON', entry: 'open', notes: '' },
  { seedKey: 'scgcon-san-diego-2027', name: 'SCG CON San Diego', start: '2027-02-05', end: '2027-02-07', kind: 'national', format: 'standard', place: 'San Diego, CA', entry: 'invite', notes: 'Regional Championship.', link: 'https://scgcon.starcitygames.com/event/scg-con-san-diego-2027/' },
  { seedKey: 'f2f-vancouver-2027-rc', name: 'F2F Tour Vancouver', start: '2027-02-05', end: '2027-02-07', kind: 'national', format: 'standard', place: 'Vancouver, BC', entry: 'invite', notes: 'Regional Championship (Canada).' },
  { seedKey: 'spotlight-nauctis-toronto-2027', name: 'Magic Spotlight: Nauctis', start: '2027-03-20', end: '2027-03-21', kind: 'national', format: 'limited', place: 'F2F Tour, Toronto, ON', entry: 'open', notes: 'Top 8 get Pro Tour invites.', link: 'https://f2ftour.com/' },
  { seedKey: 'scgcon-louisville-2027', name: 'SCG CON Louisville', start: '2027-04-16', end: '2027-04-18', kind: 'national', format: 'pioneer', place: 'Louisville, KY', entry: 'invite', notes: 'Regional Championship.', link: 'https://scgcon.starcitygames.com/event/scg-con-louisville/' },
  { seedKey: 'scgcon-seattle-2027', name: 'Magic Spotlight: Marvel Darkhold Destiny', start: '2027-04-24', end: '2027-04-25', kind: 'national', format: 'modern', place: 'SCG CON, Seattle, WA', entry: 'open', notes: 'Top 8 get Pro Tour invites.' },
  { seedKey: 'scgcon-richmond-2027', name: 'SCG CON Richmond', start: '2027-05-22', end: '2027-05-24', kind: 'national', format: 'pioneer', place: 'Richmond, VA', entry: 'invite', notes: 'Regional Championship.' },
  { seedKey: 'scgcon-hartford-2027', name: 'Magic Spotlight: Kamigawa Titanbreach', start: '2027-06-12', end: '2027-06-13', kind: 'national', format: 'limited', place: 'SCG CON, Hartford, CT', entry: 'open', notes: 'Top 8 get Pro Tour invites.' },
  { seedKey: 'spotlight-titanbreach-montreal-2027', name: 'Magic Spotlight: Kamigawa Titanbreach', start: '2027-07-24', end: '2027-07-25', kind: 'national', format: 'limited', place: 'F2F Tour, Montreal, QC', entry: 'open', notes: 'Top 8 get Pro Tour invites.', link: 'https://f2ftour.com/' },
  { seedKey: 'spotlight-team-dc-2027', name: 'Magic Spotlight: Team Limited', start: '2027-08-14', end: '2027-08-15', kind: 'national', format: 'limited', place: 'SCG CON, Washington, DC', entry: 'open', notes: 'Three-player teams. Top 4 teams get Pro Tour invites.' },
  { seedKey: 'spotlight-zhalfir-dfw-2027', name: 'Magic Spotlight: Zhalfir', start: '2027-10-23', end: '2027-10-24', kind: 'national', format: 'pioneer', place: 'SCG CON, Dallas–Fort Worth, TX', entry: 'open', notes: 'Top 8 get Pro Tour invites.' },
  // Invitation only: Pro Tours, Limited Championship, Worlds.
  { seedKey: 'pt-nauctis-2027', name: 'Pro Tour Nauctis', start: '2027-02-26', end: '2027-02-28', kind: 'national', format: 'modern', place: 'MagicCon, Detroit, MI', entry: 'invite', notes: 'Modern and Nauctis draft.' },
  { seedKey: 'pt-tokyo-2027', name: 'Pro Tour Tokyo', start: '2027-05-14', end: '2027-05-16', kind: 'national', format: 'standard', place: 'MagicCon, Tokyo, Japan', entry: 'invite', notes: 'Standard and draft. Invites come from the January–February Standard RCs.' },
  { seedKey: 'limited-championship-2027', name: 'Limited Championship', start: '2027-06-18', end: '2027-06-20', kind: 'national', format: 'limited', place: 'Minneapolis, MN', entry: 'invite', notes: '' },
  { seedKey: 'pt-las-vegas-2027', name: 'Pro Tour Las Vegas', start: '2027-08-27', end: '2027-08-29', kind: 'national', format: 'standard', place: 'Las Vegas, NV', entry: 'invite', notes: 'Standard and draft.' },
  { seedKey: 'worlds-2027', name: 'World Championship', start: '2027-12-03', end: '2027-12-05', kind: 'national', format: 'standard', place: 'Amsterdam, Netherlands', entry: 'invite', notes: 'Standard and draft.' },
];

/** The seeded fields of an event, as a string, to tell whether anyone has edited it since. */
export const SEED_FIELDS = ['name', 'start', 'end', 'time', 'kind', 'format', 'place', 'entry', 'link', 'notes'] as const;
export const seedHash = (e: Partial<TourEvent>) => JSON.stringify(SEED_FIELDS.map((k) => e[k] ?? ''));
