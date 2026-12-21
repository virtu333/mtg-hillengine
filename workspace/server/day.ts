/**
 * The calendar day where the team plays. Dates the server picks (day sessions, which events are
 * past, daily limits) use it: a UTC date changes at 4 PM Pacific, in the middle of a test night.
 * TEAM_TIME_ZONE sets the zone.
 */
const DEFAULT_ZONE = 'America/Los_Angeles';

const formatter = (timeZone: string) => new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' });
const formatters = new Map<string, Intl.DateTimeFormat>();

/** The calendar day in a time zone, e.g. 2026-12-16. */
export function dayIn(timeZone: string, at = new Date()): string {
  let f = formatters.get(timeZone);
  if (!f) formatters.set(timeZone, (f = formatter(timeZone)));
  return f.format(at);
}

export const TEAM_ZONE = (() => {
  const zone = process.env.TEAM_TIME_ZONE?.trim() || DEFAULT_ZONE;
  try { formatter(zone); return zone; } catch { console.error(`TEAM_TIME_ZONE "${zone}" is not a time zone. Using ${DEFAULT_ZONE}.`); return DEFAULT_ZONE; }
})();

/** The team's day at a stored time, or today. A time that can't be read counts as now. */
export function teamDay(at?: string): string {
  const t = at === undefined ? NaN : Date.parse(at);
  return dayIn(TEAM_ZONE, Number.isNaN(t) ? new Date() : new Date(t));
}
