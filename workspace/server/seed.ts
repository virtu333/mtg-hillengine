/**
 * Starting decks: a one-time import of a format's meta lists in seed/ (standard-meta.json, modern-meta.json).
 *
 * Runs on every start but only adds what is missing. A seeded deck is recorded by name, so a deck the team
 * later edits, renames, archives or deletes is never touched or re-added. If a deck with the same name already
 * exists in the manifest's format, for example one registered without a list when a match against it was logged,
 * the seed adds the list as its first version and leaves it alone otherwise. Decks of other formats never match.
 *
 * `kindChanges` move a named deck between "ours" and "gauntlet" once, for decks seeded before the team's choice
 * changed. Each change is recorded by id, so moving the deck back later is never undone by a restart.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import type { CardIndex } from '../shared/cards.ts';
import { parseDecklist, resolveNames, type DeckLists } from '../shared/decklist.ts';
import type { Deck, DeckVersion } from '../shared/model.ts';
import { deckHash } from './app.ts';
import type { Store } from './store.ts';

export interface SeedManifest {
  id: string;
  /** The format every deck in the manifest belongs to. Standard when unset. */
  format?: string;
  source: string;
  decks: { name: string; kind: Deck['kind']; fieldShare?: number; file: string; url?: string }[];
  kindChanges?: { id: string; name: string; kind: Deck['kind'] }[];
}

interface SeedRecord { id: string; seeded: string[]; changes?: string[]; updatedAt: string }

export interface SeedResult { added: string[]; listed: string[]; skipped: string[]; moved: string[]; unknownCards: Record<string, string[]> }

export function seedDecks(store: Store, cards: CardIndex, manifestFile: string): SeedResult | undefined {
  if (!existsSync(manifestFile)) return undefined;
  // Without card data, names can't be resolved to their printed spelling and the hashes would not match later
  // imports of the same list. Wait for a start with cards.
  if (!cards.db.cards.length) {
    console.warn('Starting decks not loaded: no card database yet.');
    return undefined;
  }
  const manifest = JSON.parse(readFileSync(manifestFile, 'utf8')) as SeedManifest;
  const format = manifest.format ?? 'standard';
  const inFormat = (d: Deck) => (d.format ?? 'standard') === format;
  const dir = path.dirname(manifestFile);
  const now = new Date().toISOString();
  const result: SeedResult = { added: [], listed: [], skipped: [], moved: [], unknownCards: {} };

  store.transaction(() => {
    const record = store.get<SeedRecord>('seeds', manifest.id) ?? { id: manifest.id, seeded: [], updatedAt: now };
    const done = new Set(record.seeded.map((n) => n.toLowerCase()));
    const decks = store.all<Deck>('decks');
    const versions = store.all<DeckVersion>('versions');

    for (const s of manifest.decks) {
      const key = s.name.trim().toLowerCase();
      if (done.has(key)) continue;
      const text = readFileSync(path.join(dir, s.file), 'utf8');
      const parsed = parseDecklist(text);
      const r = resolveNames(parsed, cards);
      if (r.unknown.length) result.unknownCards[s.name] = r.unknown;
      const lists: DeckLists = { main: r.main, side: r.side, companion: r.companion };
      const notes = `Starting list: ${manifest.source}.${s.url ? ` ${s.url}` : ''}`;
      const version = (deckId: string): DeckVersion => ({ id: store.newId(), deckId, number: 1, hash: deckHash(lists), ...lists, notes, source: 'mtgo', createdBy: 'Seed', createdAt: now });

      const existing = decks.filter((d) => inFormat(d) && d.name.trim().toLowerCase() === key);
      if (existing.length) {
        const empty = existing.length === 1 && !versions.some((v) => v.deckId === existing[0].id) ? existing[0] : undefined;
        if (empty) {
          // A placeholder from match logging: give it the list, and the seed's share if it had none. Its type stays.
          if (empty.fieldShare === undefined) store.put('decks', { ...empty, fieldShare: s.fieldShare });
          store.put('versions', version(empty.id));
          result.listed.push(s.name);
        } else {
          result.skipped.push(s.name);
        }
      } else {
        const deck: Deck = { id: store.newId(), name: s.name.trim(), format, kind: s.kind, fieldShare: s.fieldShare, createdAt: now };
        store.put('decks', deck);
        store.put('versions', version(deck.id));
        result.added.push(s.name);
      }
      record.seeded.push(s.name);
      done.add(key);
    }

    const applied = new Set(record.changes ?? []);
    for (const c of manifest.kindChanges ?? []) {
      if (applied.has(c.id)) continue;
      const key = c.name.trim().toLowerCase();
      const matches = store.all<Deck>('decks').filter((d) => d.name.trim().toLowerCase() === key && inFormat(d));
      // Only an unambiguous match moves; either way the change is spent, so the team's later choice stands.
      if (matches.length === 1 && matches[0].kind !== c.kind) {
        store.put('decks', { ...matches[0], kind: c.kind });
        result.moved.push(c.name);
      }
      record.changes = [...(record.changes ?? []), c.id];
      applied.add(c.id);
    }
    record.updatedAt = now;
    store.put('seeds', record);
  });

  const parts = [
    result.added.length && `added ${result.added.length}`,
    result.listed.length && `listed ${result.listed.length} existing`,
    result.skipped.length && `kept ${result.skipped.length} existing (${result.skipped.join(', ')})`,
    result.moved.length && `moved ${result.moved.join(', ')}`,
  ].filter(Boolean);
  if (parts.length) console.log(`Starting decks (${format}): ${parts.join('; ')}.`);
  for (const [deck, names] of Object.entries(result.unknownCards)) console.warn(`Starting deck ${deck}: cards not in the card database: ${names.join(', ')}`);
  return result;
}

/**
 * Starting results: simulator reports and outside matchup data in seed/results/, each sent once through the
 * same ingest endpoints a person would use. A file is recorded by name when it goes in, so deleting what it
 * created is never undone by a restart; a changed report therefore needs a new file name. Runs after the
 * starting decks so the reports find their lists. `token` is the server's own per-process request token.
 */
export async function seedResults(app: { request: (path: string, init: RequestInit) => Response | Promise<Response> }, store: Store, cards: CardIndex, dir: string, token?: string): Promise<string[]> {
  if (!existsSync(dir)) return [];
  // Sim reports match decks by list hash, which needs card names resolved the same way the seed did.
  if (!cards.db.cards.length) return [];
  const record = store.get<SeedRecord>('seeds', 'results') ?? { id: 'results', seeded: [], updatedAt: new Date().toISOString() };
  const sent: string[] = [];
  for (const file of readdirSync(dir).filter((f) => f.endsWith('.json')).sort()) {
    if (record.seeded.includes(file)) continue;
    let body: string, kind: string;
    try {
      body = readFileSync(path.join(dir, file), 'utf8');
      const parsed = JSON.parse(body);
      if (!parsed || typeof parsed !== 'object') throw new Error('not an object');
      kind = 'studies' in parsed ? 'sim' : 'outside';
    } catch (e) {
      console.warn(`Starting results ${file}: unreadable (${(e as Error).message}).`);
      continue;
    }
    const headers: Record<string, string> = { 'content-type': 'application/json' };
    if (token) headers.authorization = `Bearer ${token}`;
    const res = await app.request(`/api/ingest/${kind}`, { method: 'POST', headers, body });
    if (!res.ok) { console.warn(`Starting results ${file}: ${res.status} ${JSON.stringify(await res.json().catch(() => ({})))}`); continue; }
    // Saved after each file, so a later failure cannot make a restart send this one again.
    record.seeded.push(file);
    record.updatedAt = new Date().toISOString();
    store.put('seeds', record);
    sent.push(file);
  }
  if (sent.length) console.log(`Starting results: ${sent.join(', ')}.`);
  return sent;
}
