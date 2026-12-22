/**
 * Decklist text parsing and export.
 * Accepts Arena exports ("Deck" / "Sideboard" headers, "4 Name (SET) 123"),
 * MTGO .txt/.dek-as-text (blank line before the sideboard, or "SB:" prefixes),
 * and plain "4x Name" lists.
 */
import { CardIndex, cardKey } from './cards.ts';

export interface Entry { name: string; qty: number }
export interface DeckLists { main: Entry[]; side: Entry[]; companion?: string }

export interface ParseResult extends DeckLists {
  /** Lines that could not be read as "count name". */
  unreadable: string[];
}

const SECTION = /^(deck|main ?deck|maindeck|main|sideboard|side ?board|companion|commander|about|name\s.*)\s*:?\s*$/i;

/** Parse a decklist pasted from Arena, MTGO, or a deck site. Names are not resolved here. */
export function parseDecklist(text: string): ParseResult {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const main: Entry[] = [];
  const side: Entry[] = [];
  const unreadable: string[] = [];
  let companion: string | undefined;
  let section: 'main' | 'side' | 'companion' | 'skip' = 'main';
  let sawCards = false;
  let sawHeader = false;

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || line.startsWith('//') || line.startsWith('#')) {
      // MTGO: a blank line after the main deck starts the sideboard (only when no headers are used).
      if (!line && sawCards && !sawHeader && section === 'main') section = 'side';
      continue;
    }
    const header = line.match(SECTION);
    if (header) {
      sawHeader = true;
      const h = header[1].toLowerCase();
      if (h.startsWith('side')) section = 'side';
      else if (h === 'companion') section = 'companion';
      else if (h === 'commander' || h === 'about' || h.startsWith('name')) section = 'skip';
      else section = 'main';
      continue;
    }
    if (section === 'skip') continue;
    let target = section;
    let body = line;
    const sb = body.match(/^SB:\s*(.*)$/i);
    if (sb) { target = 'side'; body = sb[1]; }
    const m = body.match(/^(\d+)\s*x?\s+(.+?)$/i);
    if (!m) { unreadable.push(line); continue; }
    const qty = Number(m[1]);
    const name = cleanName(m[2]);
    if (!name || qty <= 0) { unreadable.push(line); continue; }
    sawCards = true;
    if (target === 'companion') {
      companion = name;
      // Arena lists the companion separately and again in the sideboard; MTGO lists it only in the sideboard.
      continue;
    }
    add(target === 'side' ? side : main, name, qty);
  }
  // Arena puts the companion in the sideboard too. If it is missing there, add it.
  if (companion && !side.some((e) => cardKey(e.name) === cardKey(companion!))) add(side, companion, 1);
  return { main, side, companion, unreadable };
}

/** Strip Arena set/collector suffixes like " (MOM) 123" and trailing foil/markers. */
function cleanName(s: string): string {
  return s
    .replace(/\s+\*[A-Z]+\*\s*$/i, '')
    .replace(/\s+\([A-Z0-9]{2,6}\)\s*[\w-]*\s*$/i, '')
    .replace(/\s+\*[A-Z]+\*\s*$/i, '')
    .replace(/\s*\/{2,3}\s*/g, ' // ')
    .trim();
}

function add(list: Entry[], name: string, qty: number) {
  const k = cardKey(name);
  const hit = list.find((e) => cardKey(e.name) === k);
  if (hit) hit.qty += qty;
  else list.push({ name, qty });
}

export interface Resolved extends DeckLists { unknown: string[] }

/** Replace each name with its Oracle spelling. Unknown names are kept as typed and reported. */
export function resolveNames(lists: DeckLists, index: CardIndex): Resolved {
  const unknown: string[] = [];
  const fix = (es: Entry[]) => {
    const out: Entry[] = [];
    for (const e of es) {
      const c = index.get(e.name);
      if (!c) unknown.push(e.name);
      add(out, c ? c.name : e.name, e.qty);
    }
    return out;
  };
  const companion = lists.companion ? index.get(lists.companion)?.name ?? lists.companion : undefined;
  return { main: fix(lists.main), side: fix(lists.side), companion, unknown };
}

export const count = (es: Entry[]) => es.reduce((n, e) => n + e.qty, 0);

/** Canonical text used for hashing: sorted, lowercase keys, main and side separated. */
export function canonicalDeck(lists: DeckLists): string {
  const fmt = (es: Entry[]) => {
    const m = new Map<string, number>();
    for (const e of es) m.set(cardKey(e.name), (m.get(cardKey(e.name)) ?? 0) + e.qty);
    return [...m].filter(([, q]) => q > 0).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([n, q]) => `${q} ${n}`).join('\n');
  };
  return `main\n${fmt(lists.main)}\nside\n${fmt(lists.side)}\ncompanion\n${lists.companion ? cardKey(lists.companion) : ''}`;
}

export function exportMtgo(lists: DeckLists): string {
  const l = (es: Entry[]) => es.map((e) => `${e.qty} ${e.name}`).join('\n');
  return `${l(lists.main)}\n\n${l(lists.side)}\n`;
}

export function exportArena(lists: DeckLists, index?: CardIndex): string {
  const l = (es: Entry[]) =>
    es.map((e) => {
      const c = index?.get(e.name);
      // Arena writes split cards with "///"; it accepts names without set codes.
      const name = e.name.replace(/ \/\/ /g, ' /// ');
      return c?.set && c.collectorNumber ? `${e.qty} ${name} (${c.set}) ${c.collectorNumber}` : `${e.qty} ${name}`;
    }).join('\n');
  const parts: string[] = [];
  if (lists.companion) parts.push(`Companion\n1 ${lists.companion}\n`);
  parts.push(`Deck\n${l(lists.main)}\n`);
  if (lists.side.length) parts.push(`Sideboard\n${l(lists.side)}\n`);
  return parts.join('\n');
}

export interface DiffLine { name: string; before: number; after: number; zone: 'main' | 'side' }

/** Card-count differences from `a` to `b`, by zone. */
export function diffDecks(a: DeckLists, b: DeckLists): DiffLine[] {
  const out: DiffLine[] = [];
  for (const zone of ['main', 'side'] as const) {
    const names = new Map<string, string>();
    const qa = new Map<string, number>();
    const qb = new Map<string, number>();
    for (const e of a[zone]) { names.set(cardKey(e.name), e.name); qa.set(cardKey(e.name), (qa.get(cardKey(e.name)) ?? 0) + e.qty); }
    for (const e of b[zone]) { names.set(cardKey(e.name), e.name); qb.set(cardKey(e.name), (qb.get(cardKey(e.name)) ?? 0) + e.qty); }
    for (const [k, name] of names) {
      const before = qa.get(k) ?? 0;
      const after = qb.get(k) ?? 0;
      if (before !== after) out.push({ name, before, after, zone });
    }
  }
  return out.sort((x, y) => (x.zone === y.zone ? (y.after - y.before) - (x.after - x.before) : x.zone === 'main' ? -1 : 1));
}

/** `mine` with the changes made from `base` to `theirs` applied too: what two edits of one list add up to. */
export function mergeDecks(base: DeckLists, theirs: DeckLists, mine: DeckLists): DeckLists {
  const out: DeckLists = { main: mine.main.map((e) => ({ ...e })), side: mine.side.map((e) => ({ ...e })), companion: mine.companion === base.companion ? theirs.companion : mine.companion };
  const own = new Set(diffDecks(base, mine).map((d) => `${d.zone}:${cardKey(d.name)}`));
  for (const d of diffDecks(base, theirs)) {
    // A card both edits changed keeps my count.
    if (own.has(`${d.zone}:${cardKey(d.name)}`)) continue;
    const rest = out[d.zone].filter((e) => cardKey(e.name) !== cardKey(d.name));
    const at = out[d.zone].findIndex((e) => cardKey(e.name) === cardKey(d.name));
    if (d.after > 0) rest.splice(at < 0 ? rest.length : at, 0, { name: d.name, qty: d.after });
    out[d.zone] = rest;
  }
  return out;
}
