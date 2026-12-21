/** What the Home page shows from the team's own records: the event ahead, matches per day, and the latest results. */
import { matchDate, matchResult, opponentDeckId } from './analytics.ts';
import { addDays, testingWindow, type TourEvent } from './events.ts';
import type { Deck, DeckVersion, Match, Session } from './model.ts';

export interface HomeMatch { id: string; sessionId: string; date: string; a: string; b: string; aPlayer?: string; bPlayer?: string; result: 'a' | 'b' | 'draw'; aWins: number; bWins: number }
export interface HomeView {
  today: string;
  /** The event the team is getting ready for. */
  event?: TourEvent;
  /** Other events before it that someone is going to. */
  before: { id: string; name: string; start: string }[];
  /** Matches played on each day since `from`; days with none are left out. */
  days: { from: string; counts: Record<string, number>; total: number };
  latest: HomeMatch[];
}

/** Days shown when there is no event to count from. */
const NO_EVENT_DAYS = 30;
/** Never more than this many days back, so a long testing window still reads as a chart. */
const MAX_DAYS = 70;

export function buildHome(input: { events: TourEvent[]; matches: Match[]; sessions: Session[]; versions: DeckVersion[]; decks: Deck[]; format: string; today: string }): HomeView {
  const { today, format } = input;
  const ahead = input.events.filter((e) => (e.end || e.start) >= today && e.format === format).sort((a, b) => a.start.localeCompare(b.start));
  const attended = (e: TourEvent) => Object.keys(e.people).length > 0;
  const event = ahead.find((e) => e.target) ?? ahead.find(attended);
  const start = event ? testingWindow(event).from : addDays(today, -NO_EVENT_DAYS);
  const oldest = addDays(today, -MAX_DAYS);
  // A window that opens later than today (or yesterday) has nothing to show yet.
  const from = start > addDays(today, -7) ? addDays(today, -NO_EVENT_DAYS) : start < oldest ? oldest : start;

  const sessions = new Map(input.sessions.map((s) => [s.id, s]));
  const versions = new Map(input.versions.map((v) => [v.id, v]));
  const names = new Map(input.decks.map((d) => [d.id, d.name]));
  const played = input.matches.filter((m) => m.complete && m.format === format).map((m) => ({ m, date: matchDate(m, sessions) }));
  const counts: Record<string, number> = {};
  let total = 0;
  for (const { date } of played) if (date >= from && date <= today) { counts[date] = (counts[date] ?? 0) + 1; total++; }
  const latest = played.sort((x, y) => y.date.localeCompare(x.date) || y.m.createdAt.localeCompare(x.m.createdAt)).slice(0, 5).map(({ m, date }): HomeMatch => ({
    id: m.id, sessionId: m.sessionId, date,
    a: names.get(versions.get(m.aVersionId)?.deckId ?? '') ?? 'Unknown deck', b: names.get(opponentDeckId(m, versions) ?? '') ?? 'Unknown deck',
    aPlayer: m.aPlayer, bPlayer: m.bPlayer, result: matchResult(m),
    aWins: m.games.filter((g) => g.winner === 'a').length, bWins: m.games.filter((g) => g.winner === 'b').length,
  }));
  const before = event ? input.events.filter((e) => e.id !== event.id && e.start > today && e.start < event.start && attended(e)).sort((a, b) => a.start.localeCompare(b.start)).slice(0, 3).map((e) => ({ id: e.id, name: e.name, start: e.start })) : [];
  return { today, event, before, days: { from, counts, total }, latest };
}
