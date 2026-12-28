/**
 * Meta shares from MTGGoldfish's metagame pages: a weekly refresh, and one an admin can run at most once a day.
 * When the page can't be read, the shares come from MTGO instead (mtgo.ts).
 * Parsing and matching are pure; the route in app.ts fetches the pages and writes the changes.
 */
import type { Deck, Id } from '../shared/model.ts';

export const GOLDFISH = 'https://www.mtggoldfish.com';
/** Formats with a MTGGoldfish metagame page. Limited has none. */
export const META_FORMATS = ['standard', 'pioneer', 'modern'] as const;
/** A new archetype becomes a deck once it has this share of the metagame. */
export const ADD_SHARE = 0.01;
/** At most this many new decks per refresh, so a page change can't flood the list. */
export const MAX_ADDS = 8;
export const REFRESH_DAYS = 7;
export const MANUAL_GAP_HOURS = 24;

export interface Archetype { name: string; slug: string; share: number; decks: number }

/** One refresh, kept so the next one knows when the last ran and the team can see what changed. */
export interface MetaRefresh {
  id: Id;
  format: string;
  at: string;
  /** Unset: MTGGoldfish. "mtgo": its page couldn't be read, and the shares are MTGO's (the Videre Project). */
  source?: 'mtgo';
  /** Who pressed Update; unset for the weekly run. */
  by?: string;
  total: number;
  updated: number;
  added: string[];
  /** Decks whose archetype left the page: their share is cleared, the deck is kept. */
  dropped: string[];
  /** New archetypes that couldn't be added, with why. */
  skipped: string[];
  /** The page as read, for the Metagame page's MTGGoldfish column. Refreshes before it was kept have none. */
  page?: Archetype[];
}

const SLUG = /\/archetype\/([^"#?/\s]+)/;
/** "https://www.mtggoldfish.com/archetype/standard-4c-control-woe#paper" -> "standard-4c-control-woe". */
export const slugOf = (url: string | undefined) => (url ? SLUG.exec(url)?.[1] : undefined);

const unescape = (s: string) => s.replace(/&amp;/g, '&').replace(/&#39;|&apos;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>');

/** Archetypes on a metagame page (/metagame/<format>/full), in page order. */
export function parseMetagame(html: string): Archetype[] {
  const out: Archetype[] = [];
  // The site has written its attributes with single quotes and, since December 23, 2026, with double quotes.
  for (const tile of html.split(/<div class=["']archetype-tile["']/).slice(1)) {
    const link = /<span class=["']deck-price-paper["']>\s*<a href=["']\/archetype\/([^"'#]+)#paper["']>([^<]+)<\/a>/.exec(tile);
    const stat = /archetype-tile-statistic-value["']>\s*([\d.]+)%\s*<span class=["']archetype-tile-statistic-value-extra-data["']>\s*\((\d+)\)/.exec(tile);
    if (!link || !stat) continue;
    out.push({ slug: link[1], name: unescape(link[2]).trim(), share: Math.round(Number(stat[1]) * 10) / 1000, decks: Number(stat[2]) });
  }
  return out;
}

/** What a page we couldn't read looks like, for the server log: a check page and a changed layout need different fixes. */
export function describePage(html: string): string {
  const title = /<title[^>]*>([^<]*)/i.exec(html)?.[1].trim() ?? 'no title';
  const at = html.search(/deck-price-paper/);
  const near = at < 0 ? 'no archetypes' : html.slice(Math.max(0, at - 100), at + 1800).replace(/\s+/g, ' ');
  return `"${title}", ${html.length} characters; ${near}`;
}

/** The featured list's download id on an archetype page. */
export const featuredDeckId = (html: string) => /href=["']\/deck\/download\/(\d+)["']/.exec(html)?.[1];

export interface RefreshPlan {
  updates: { deckId: Id; share: number; slug: string }[];
  dropped: Deck[];
  adds: Archetype[];
}

/**
 * Match the page to the format's decks: by the archetype a deck was matched to before, then by the
 * archetype link its starting list came from (`seedUrls`, by "format:lowercase name"), then by name.
 * When a deck's archetype link is gone from the page (MTGGoldfish renamed the slug), an archetype of the
 * same name that no other deck holds takes its place. A deck that was never matched to an archetype keeps
 * whatever share someone typed.
 */
export function planRefresh(decks: Deck[], format: string, page: Archetype[], seedUrls: Map<string, string> = new Map()): RefreshPlan {
  const live = decks.filter((d) => d.format === format && !d.archived);
  const bySlug = new Map(page.map((a) => [a.slug, a]));
  const byName = new Map(page.map((a) => [a.name.toLowerCase(), a]));
  const matched = new Set<string>();
  const updates: RefreshPlan['updates'] = [];
  const dropped: Deck[] = [];
  const knownOf = (d: Deck) => d.metaSlug ?? slugOf(seedUrls.get(`${format}:${d.name.toLowerCase()}`));
  // Links first, so a name match never takes an archetype another deck holds by link.
  const stale: Deck[] = [];
  for (const d of live) {
    const known = knownOf(d);
    const a = known ? bySlug.get(known) : undefined;
    if (a) { matched.add(a.slug); updates.push({ deckId: d.id, share: a.share, slug: a.slug }); }
    else stale.push(d);
  }
  for (const d of stale) {
    const a = byName.get(d.name.toLowerCase());
    if (a && !matched.has(a.slug)) { matched.add(a.slug); updates.push({ deckId: d.id, share: a.share, slug: a.slug }); }
    else if (knownOf(d) && d.fieldShare) dropped.push(d);
  }
  const taken = new Set(live.map((d) => d.name.toLowerCase()));
  const adds = page.filter((a) => !matched.has(a.slug) && a.share >= ADD_SHARE && !taken.has(a.name.toLowerCase())).slice(0, MAX_ADDS);
  return { updates, dropped, adds };
}

/** Whether a manual refresh may run now, and if not, when it can. */
export function manualWait(last: MetaRefresh | undefined, now = Date.now()): number {
  if (!last) return 0;
  return Math.max(0, Date.parse(last.at) + MANUAL_GAP_HOURS * 3_600_000 - now);
}

/** Whether the weekly run is due. */
export const weeklyDue = (last: MetaRefresh | undefined, now = Date.now()) => !last || now - Date.parse(last.at) >= REFRESH_DAYS * 86_400_000;
