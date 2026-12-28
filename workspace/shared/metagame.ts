/**
 * The Metagame page: shares from MTGO (the Videre Project), MTGGoldfish and numbers the team adds,
 * matched to the team's decks by name. Everything here is pure; server/metagame.ts fetches and stores.
 */
import type { Deck, Id } from './model.ts';
import { wilson } from './stats.ts';

/** Where a deck name comes from. Paper events and reads share "other". */
export const NAME_SITES = ['mtgo', 'goldfish', 'arena', 'other'] as const;
export type NameSite = (typeof NAME_SITES)[number];
export const SITE_LABEL: Record<NameSite, string> = { mtgo: 'MTGO', goldfish: 'MTGGoldfish', arena: 'Arena ladder', other: 'Other' };

/** A name someone matched by hand: this site's label is our deck, or counts as other. */
export interface MetaName {
  /** nameKey(format, site, label) */
  id: string;
  format: string;
  site: NameSite;
  /** As the site writes it. */
  label: string;
  deckId?: Id;
  /** Not one of our decks; keep it out of the not-matched list. */
  other?: boolean;
  by?: string;
  at: string;
}
export const nameKey = (format: string, site: NameSite, label: string) => `${format}:${site}:${norm(label)}`;

/** Lowercase, punctuation as spaces: "Mono-Green Landfall" and "mono green landfall" are the same name. */
export const norm = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();

export const NUMBER_KINDS = ['arena', 'event', 'read'] as const;
export type NumberKind = (typeof NUMBER_KINDS)[number];
export const siteOfKind = (k: NumberKind): NameSite => (k === 'arena' ? 'arena' : 'other');

export interface NumberRow { name: string; share?: number; count?: number }

/** Numbers a teammate added: an Arena ladder snapshot, a paper event's field, or a read (an article). */
export interface MetaNumbers {
  id: Id;
  format: string;
  kind: NumberKind;
  title: string;
  author?: string;
  link?: string;
  /** YYYY-MM-DD */
  date: string;
  players?: number;
  /** A read's main point, in a line. */
  note?: string;
  rows: NumberRow[];
  by: string;
  createdAt: string;
}

/**
 * Lines like "Azorius Momo 12.3%", "12.3% Azorius Momo", "Azorius Momo - 4" or "4 Azorius Momo".
 * A number with % is a share, a whole number without is a count. Lines with neither are skipped.
 */
export function parseNumbers(text: string): NumberRow[] {
  const rows: NumberRow[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.replace(/\t/g, ' ').trim();
    if (!line) continue;
    let m = /^(.*?)[\s:,–—-]*\(?\s*(\d+(?:\.\d+)?)\s*%\s*\)?(?:\s*\(\s*\d+\s*\))?\s*$/.exec(line);
    if (m && m[1].trim()) { rows.push({ name: clean(m[1]), share: Number(m[2]) / 100 }); continue; }
    m = /^(\d+(?:\.\d+)?)\s*%\s*[\s:,–—-]*(.+)$/.exec(line);
    if (m) { rows.push({ name: clean(m[2]), share: Number(m[1]) / 100 }); continue; }
    m = /^(.*?[^\d\s])[\s:,–—-]+\(?(\d+)\)?$/.exec(line);
    if (m) { rows.push({ name: clean(m[1]), count: Number(m[2]) }); continue; }
    m = /^(\d+)\s*[x×]?\s+(.+)$/.exec(line);
    if (m) { rows.push({ name: clean(m[2]), count: Number(m[1]) }); continue; }
  }
  // The same name twice adds up.
  const out = new Map<string, NumberRow>();
  for (const r of rows) {
    if (!r.name) continue;
    const k = norm(r.name);
    const prev = out.get(k);
    if (!prev) out.set(k, r);
    else out.set(k, { name: prev.name, share: add(prev.share, r.share), count: add(prev.count, r.count) });
  }
  return [...out.values()];
}
const clean = (s: string) => s.replace(/^\s*#?\d+[.)]\s+/, '').replace(/^\s*#\d+\s+/, '').replace(/[\s:,–—-]+$/, '').trim();
const add = (a?: number, b?: number) => (a === undefined && b === undefined ? undefined : (a ?? 0) + (b ?? 0));

/** Each row's share of the whole: given shares as they are, counts over their total. */
export function sharesOf(rows: NumberRow[]): { name: string; share: number; count?: number }[] {
  const total = rows.reduce((n, r) => n + (r.count ?? 0), 0);
  return rows.map((r) => ({ name: r.name, count: r.count, share: r.share ?? (total ? (r.count ?? 0) / total : 0) }));
}

export type NameMatch = { deckId: Id; how: 'set' | 'name' | 'link' } | { other: true; how: 'set' } | undefined;

/**
 * Which deck a site's name is: one set by hand first, then the MTGGoldfish archetype a deck holds
 * (goldfish only), then the same name. An MTGO name also matches the name in a deck's MTGGoldfish link, since
 * the two sites mostly name archetypes alike: a deck we call Dimir Frog holds "modern-dimir-midrange", so
 * MTGO's Dimir Midrange is that deck. Archived decks and other formats never match.
 */
export function matchName(label: string, site: NameSite, format: string, decks: Deck[], names: Map<string, MetaName>, slug?: string): NameMatch {
  const set = names.get(nameKey(format, site, label));
  const live = decks.filter((d) => d.format === format && !d.archived);
  if (set?.other) return { other: true, how: 'set' };
  if (set?.deckId && live.some((d) => d.id === set.deckId)) return { deckId: set.deckId, how: 'set' };
  if (slug) { const d = live.find((x) => x.metaSlug === slug); if (d) return { deckId: d.id, how: 'link' }; }
  const n = norm(label);
  const d = live.find((x) => norm(x.name) === n);
  if (d) return { deckId: d.id, how: 'name' };
  const linked = site === 'mtgo' ? live.find((x) => x.metaSlug && slugNames(x.metaSlug, format, n)) : undefined;
  return linked ? { deckId: linked.id, how: 'link' } : undefined;
}

/** Whether a MTGGoldfish slug spells this name, setting aside its format, set code and id: "standard-lifegain-woe" is "lifegain". */
function slugNames(slug: string, format: string, name: string): boolean {
  let s = norm(slug).replace(/ [0-9a-f]{8} [0-9a-f]{4} [0-9a-f]{4} [0-9a-f]{4} [0-9a-f]{12}$/, '');
  if (s.startsWith(`${format} `)) s = s.slice(format.length + 1);
  return s === name || (s.startsWith(`${name} `) && /^[a-z0-9]{3}$/.test(s.slice(name.length + 1)));
}

/** One archetype's numbers from Videre, with the strings ("10.01%", "±4.08%") made numbers (0..1). */
export interface VidereRow {
  id: number | null;
  archetype: string;
  count: number;
  share: number;
  matches: number;
  winrate: number;
}
const frac = (s: unknown) => { const n = parseFloat(String(s ?? '').replace(/[±%\s]/g, '')); return Number.isFinite(n) ? n / 100 : 0; };
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function videreRows(json: any): VidereRow[] {
  const data = Array.isArray(json?.data) ? json.data : [];
  return data.filter((r: any) => typeof r?.archetype === 'string').map((r: any) => ({
    id: typeof r.id === 'number' ? r.id : null,
    archetype: r.archetype,
    count: Number(r.count) || 0,
    share: frac(r.percentage),
    matches: Number(r.match_count) || 0,
    winrate: frac(r.match_winrate),
  }));
}
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function videreMatchups(json: any): { archetype: string; matches: number; winrate: number }[] {
  const row = Array.isArray(json?.data) ? json.data[0] : undefined;
  const list = Array.isArray(row?.matchups) ? row.matchups : [];
  return list.filter((r: any) => typeof r?.archetype === 'string').map((r: any) => ({ archetype: r.archetype, matches: Number(r.match_count) || 0, winrate: frac(r.match_winrate) }));
}
export interface VidereEvent { id: number; name: string; date: string; kind: string; players: number }
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function videreEvents(json: any): VidereEvent[] {
  const data = Array.isArray(json?.data) ? json.data : [];
  return data.filter((e: any) => typeof e?.id === 'number' && typeof e?.name === 'string')
    .map((e: any) => ({ id: e.id, name: e.name, date: String(e.date ?? '').slice(0, 10), kind: String(e.kind ?? ''), players: Number(e.players) || 0 }));
}

/** A win rate with its likely range (95%), from wins over matches. */
export interface Rate { p: number; lo: number; hi: number; n: number }
export const rateOf = (wins: number, n: number): Rate => { const w = wilson(wins, n); return { p: w.p, lo: w.lo, hi: w.hi, n }; };

/** What the Metagame table shows for one deck. Shares are 0..1; unset means the source has none. */
export interface MetaRow {
  deckId: Id;
  name: string;
  focus: boolean;
  mtgo?: number;
  mtgoBefore?: number;
  winrate?: Rate;
  goldfish?: number;
  arena?: number;
  /** Lists in the latest Challenge. */
  challenge?: number;
  /** The site names that fed this row. */
  names: Partial<Record<NameSite, string[]>>;
}

export interface Unmatched { site: NameSite; label: string; share: number; where: string }

export interface MetaSources {
  format: string;
  decks: Deck[];
  names: MetaName[];
  /** MTGO, last two weeks; the two weeks before; the last 30 days (win rates). */
  now?: VidereRow[];
  before?: VidereRow[];
  month?: VidereRow[];
  challenge?: VidereRow[];
  /** The latest MTGGoldfish page, if a refresh kept one. */
  goldfish?: { name: string; slug: string; share: number }[];
  arena?: MetaNumbers;
}

/** Put every source's numbers on the team's decks. Names nobody matched come back for the Deck names page. */
export function buildRows(s: MetaSources): { rows: MetaRow[]; unmatched: Unmatched[]; otherShare: { mtgo: number; goldfish: number; arena: number } } {
  const names = new Map(s.names.filter((n) => n.format === s.format).map((n) => [n.id, n]));
  const live = s.decks.filter((d) => d.format === s.format && !d.archived);
  const rows = new Map<Id, MetaRow>(live.map((d) => [d.id, { deckId: d.id, name: d.name, focus: d.focus ?? d.kind === 'ours', names: {} }]));
  const unmatched: Unmatched[] = [];
  const otherShare = { mtgo: 0, goldfish: 0, arena: 0 };
  const wins = new Map<Id, { w: number; n: number }>();

  const put = (site: NameSite, label: string, slug: string | undefined, where: string, share: number, apply: (r: MetaRow) => void, other: (share: number) => void) => {
    const m = matchName(label, site, s.format, live, names, slug);
    if (m && 'deckId' in m) {
      const r = rows.get(m.deckId)!;
      apply(r);
      const list = (r.names[site] ??= []);
      if (!list.includes(label)) list.push(label);
      return;
    }
    other(share);
    if (!m && share > 0) unmatched.push({ site, label, share, where });
  };
  const sum = (a: number | undefined, b: number) => (a ?? 0) + b;

  for (const v of s.now ?? []) put('mtgo', v.archetype, undefined, 'MTGO', v.share, (r) => { r.mtgo = sum(r.mtgo, v.share); }, (x) => { otherShare.mtgo += x; });
  for (const v of s.before ?? []) {
    const m = matchName(v.archetype, 'mtgo', s.format, live, names);
    if (m && 'deckId' in m) { const r = rows.get(m.deckId)!; r.mtgoBefore = sum(r.mtgoBefore, v.share); }
  }
  for (const v of s.month ?? []) {
    const m = matchName(v.archetype, 'mtgo', s.format, live, names);
    if (!(m && 'deckId' in m) || !v.matches) continue;
    const t = wins.get(m.deckId) ?? { w: 0, n: 0 };
    t.w += v.winrate * v.matches; t.n += v.matches;
    wins.set(m.deckId, t);
  }
  for (const [id, t] of wins) rows.get(id)!.winrate = rateOf(Math.round(t.w), t.n);
  for (const v of s.challenge ?? []) {
    const m = matchName(v.archetype, 'mtgo', s.format, live, names);
    if (m && 'deckId' in m) { const r = rows.get(m.deckId)!; r.challenge = sum(r.challenge, v.count); }
  }
  for (const a of s.goldfish ?? []) put('goldfish', a.name, a.slug, 'MTGGoldfish', a.share, (r) => { r.goldfish = sum(r.goldfish, a.share); }, (x) => { otherShare.goldfish += x; });
  if (!s.goldfish) for (const d of live) if (d.fieldShare !== undefined) rows.get(d.id)!.goldfish = d.fieldShare;
  if (s.arena) for (const a of sharesOf(s.arena.rows)) put('arena', a.name, undefined, s.arena.title, a.share, (r) => { r.arena = sum(r.arena, a.share); }, (x) => { otherShare.arena += x; });

  // A name with very little share isn't worth a teammate's time; the Deck names page can still show it.
  unmatched.sort((a, b) => b.share - a.share);
  return { rows: [...rows.values()], unmatched, otherShare };
}

/** A deck's results against each opponent, merged over its MTGO names and the opponents' decks. */
export interface Opponent { label: string; deckId?: Id; rate: Rate }
export function mergeMatchups(format: string, decks: Deck[], names: MetaName[], lists: { archetype: string; matches: number; winrate: number }[][]): Opponent[] {
  const byKey = new Map(names.filter((n) => n.format === format).map((n) => [n.id, n]));
  const live = decks.filter((d) => d.format === format && !d.archived);
  const acc = new Map<string, { label: string; deckId?: Id; w: number; n: number }>();
  for (const list of lists) for (const o of list) {
    const m = matchName(o.archetype, 'mtgo', format, live, byKey);
    const deckId = m && 'deckId' in m ? m.deckId : undefined;
    const key = deckId ?? `mtgo:${norm(o.archetype)}`;
    const label = deckId ? live.find((d) => d.id === deckId)!.name : o.archetype;
    const t = acc.get(key) ?? { label, deckId, w: 0, n: 0 };
    t.w += o.winrate * o.matches; t.n += o.matches;
    acc.set(key, t);
  }
  return [...acc.values()].map((t) => ({ label: t.label, deckId: t.deckId, rate: rateOf(Math.round(t.w), t.n) })).sort((a, b) => b.rate.n - a.rate.n);
}

/** YYYY-MM-DD, `days` before `day`. */
export function daysBefore(day: string, days: number): string {
  return new Date(Date.parse(`${day}T00:00:00Z`) - days * 86_400_000).toISOString().slice(0, 10);
}
/** The two-week windows the table compares: the 14 days before today, and the 14 before those. */
export function windows(today: string) {
  return { now: { from: daysBefore(today, 14), to: daysBefore(today, 1) }, before: { from: daysBefore(today, 28), to: daysBefore(today, 15) } };
}
