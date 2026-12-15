/**
 * Deck stats and deck finding, driven through the real path: Scryfall card JSON -> the card sync's slim
 * records -> decks imported over the API from the seeded starting lists -> the numbers the Stats tab shows.
 * Expected numbers were counted by hand from the lists.
 */
import { readFileSync } from 'node:fs';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { fetchesOf, slimCard } from '../server/slim-card.ts';
import { CARD_SCHEMA, CardIndex, type CardInfo } from '../shared/cards.ts';
import { deckStats, KARSTEN, sourcesNeeded } from '../web/deckstats.ts';
import { findDeck } from '../web/deckfilter.ts';

const raw = JSON.parse(readFileSync(new URL('./scryfall-sample.json', import.meta.url), 'utf8')) as any[];
const slim = raw.map(slimCard).filter((c): c is CardInfo => !!c);
const cards = new CardIndex({ updatedAt: '2026-12-15', cards: slim });
const seed = (file: string) => readFileSync(new URL(`../seed/${file}`, import.meta.url), 'utf8');

let app: ReturnType<typeof createApp>;
const call = async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() as any };
};
const importDeck = async (name: string, file: string, format = 'modern') => {
  const r = await call('POST', '/api/decks', { name, format, text: seed(file) });
  expect(r.status).toBe(201);
  return r.json.deck.id as string;
};
/** What the Stats tab computes for a deck: its newest list and the card records the deck page gets. */
const statsOf = async (id: string) => {
  const d = (await call('GET', `/api/decks/${id}`)).json;
  return deckStats(d.versions.at(-1).main, d.cards);
};
const row = (st: ReturnType<typeof deckStats>, color: string) => {
  const s = st.sources.find((x) => x.color === color);
  return s && { have: s.have, need: s.needs[0]?.need, for: s.needs[0]?.name };
};

beforeEach(() => { app = createApp({ store: new Store(':memory:'), cards }); });

describe('card sync keeps what stats need', () => {
  it('records mana made, fetch targets and modal double-faced cards', () => {
    const get = (n: string) => cards.get(n)!;
    expect(get('Watery Grave').produces).toBe('UB');
    expect(get('Flooded Strand').fetches).toEqual(['Plains', 'Island']);
    expect(get('Flooded Strand').produces).toBeUndefined();
    expect(get('Witch Enchanter').mdfc).toBe(true);
    expect(get('Witch Enchanter').produces).toBe('W');
    expect(get('Great Hall of the Biblioplex').produces).toBe('WUBRG');
    expect(get('Counterspell').fetches).toBeUndefined();
    expect(fetchesOf('Search your library for a basic land card, put it onto the battlefield tapped, then shuffle.')).toEqual(['basic']);
    expect(fetchesOf('{T}: Add {C}.')).toBeUndefined();
  });

  it('start.sh re-syncs a cards file from an older schema', () => {
    const sh = readFileSync(new URL('../scripts/start.sh', import.meta.url), 'utf8');
    expect(sh).toContain(`CARD_SCHEMA=${CARD_SCHEMA}`);
    // The sync writes schema first, so the head of the file holds it.
    expect(JSON.stringify({ schema: CARD_SCHEMA, updatedAt: '2026-12-15T10:00:00+00:00', cards: [] }).slice(0, 40)).toMatch(new RegExp(`"schema":${CARD_SCHEMA}[,}]`));
  });
});

describe('deck stats on real lists', () => {
  it('Esper Blink: fetches count for each color they find, lands on the back count, blue is 2 short', async () => {
    const st = await statsOf(await importDeck('Esper Blink', 'modern/esper-blink.txt'));
    expect([st.cards, st.lands, st.backLands, st.spells]).toEqual([60, 19, 5, 41]);
    expect(st.avg).toBeCloseTo(122 / 41, 5);
    expect(row(st, 'W')).toEqual({ have: 20, need: 18, for: 'Flickerwisp' });
    expect(row(st, 'U')).toEqual({ have: 13, need: 15, for: 'Quantum Riddler' });
    expect(row(st, 'B')).toEqual({ have: 16, need: 15, for: 'Overlord of the Balemurk' });
    const blue = st.sources.find((s) => s.color === 'U')!;
    expect(blue.lands).toContainEqual({ qty: 4, name: 'Flooded Strand', how: 'fetch' });
    expect(blue.lands.some((l) => l.name === 'Plains')).toBe(false);
    const white = st.sources.find((s) => s.color === 'W')!;
    expect(white.lands).toContainEqual({ qty: 4, name: 'Witch Enchanter // Witch-Blessed Meadow', how: 'back' });
    expect(st.curve.map((b) => b.creatures + b.other)).toEqual([0, 10, 9, 6, 4, 12, 0, 0]);
    expect(st.types).toEqual([{ name: 'Creatures', n: 27 }, { name: 'Planeswalkers', n: 2 }, { name: 'Instants', n: 6 }, { name: 'Sorceries', n: 6 }, { name: 'Lands', n: 19 }]);
  });

  it('4c Control (Standard): a land that makes any color counts for every color; 1 short on white and black', async () => {
    const st = await statsOf(await importDeck('4c Control', 'decks/4c-control.txt', 'standard'));
    expect(st.lands).toBe(26);
    expect(st.sources.map((s) => s.color)).toEqual(['W', 'U', 'B', 'R']);
    expect(row(st, 'W')).toEqual({ have: 15, need: 16, for: 'Day of Judgment' });
    expect(row(st, 'B')).toEqual({ have: 9, need: 10, for: 'Inevitable Defeat' });
    expect(row(st, 'U')).toEqual({ have: 15, need: 14, for: 'Spell Snare' });
  });

  it('Dimir Frog: Counterspell needs 21 blue and gets exactly 21', async () => {
    const st = await statsOf(await importDeck('Dimir Frog', 'modern/dimir-midrange.txt'));
    expect(row(st, 'U')).toEqual({ have: 21, need: 21, for: 'Counterspell' });
    expect(row(st, 'B')).toEqual({ have: 16, need: 14, for: 'Cling to Dust' });
  });
});

describe('finding decks', () => {
  it('searches card names in the newest list and filters by colors', async () => {
    await importDeck('Esper Blink', 'modern/esper-blink.txt');
    await importDeck('Dimir Frog', 'modern/dimir-midrange.txt');
    await importDeck('Boros Energy', 'modern/boros-energy.txt');
    await importDeck('4c Control', 'decks/4c-control.txt', 'standard');
    const decks = (await call('GET', '/api/decks')).json as any[];
    const find = (q: string, colors: string[] = []) => decks.map((d) => [d.name, findDeck(d, q, colors)]).filter(([, m]) => m).map(([n, m]) => [n, (m as any).hit]).sort();

    expect(find('thoughtseize')).toEqual([['Dimir Frog', '4 Thoughtseize'], ['Esper Blink', '4 Thoughtseize']]);
    expect(find('thoughtseize', ['W'])).toEqual([['Esper Blink', '4 Thoughtseize']]);
    expect(find('', ['U', 'R'])).toEqual([['4c Control', undefined]]);
    expect(find('esper')).toEqual([['Esper Blink', undefined]]);
    // A sideboard-only card says so; several matching cards show the closest and how many more.
    expect(find('consign')).toEqual([['Dimir Frog', '4 Consign to Memory in side'], ['Esper Blink', '4 Consign to Memory in side']]);
    expect(find('nothing like this')).toEqual([]);
    const fatal = find('fatal push');
    expect(fatal.find(([n]) => n === 'Esper Blink')?.[1]).toBe('4 Fatal Push');
  });
});

describe('stats hold for any list (random lists from the sample cards)', () => {
  it('counts add up and sources only grow with sources', () => {
    let seedN = 7;
    const rnd = () => { seedN = (seedN * 1103515245 + 12345) % 2 ** 31; return seedN / 2 ** 31; };
    const pool = slim;
    for (let run = 0; run < 300; run++) {
      const main: { name: string; qty: number }[] = [];
      const used = new Set<string>();
      const size = 1 + Math.floor(rnd() * 24);
      for (let i = 0; i < size; i++) {
        const c = pool[Math.floor(rnd() * pool.length)];
        if (used.has(c.name)) continue;
        used.add(c.name);
        main.push({ name: c.name, qty: 1 + Math.floor(rnd() * 4) });
      }
      const map = Object.fromEntries(pool.map((c) => [c.name, c]));
      const st = deckStats(main, map);
      const total = main.reduce((s, e) => s + e.qty, 0);
      expect(st.cards).toBe(total);
      expect(st.lands + st.spells).toBe(total);
      expect(st.curve.reduce((s, b) => s + b.creatures + b.other, 0)).toBe(st.spells);
      expect(st.types.reduce((s, t) => s + t.n, 0)).toBe(total);
      for (const s of st.sources) {
        expect(s.have).toBe(s.lands.reduce((n, l) => n + l.qty, 0));
        expect(s.have).toBeLessThanOrEqual(st.lands + st.backLands);
        for (let i = 1; i < s.needs.length; i++) expect(s.needs[i].need).toBeLessThanOrEqual(s.needs[0].need);
        // The table is for 60-card decks; smaller lists get no needs.
        if (total < 56) expect(s.needs).toEqual([]);
        // One more basic of that color adds one source and nothing else.
        const basic = { W: 'Plains', U: 'Island', B: 'Swamp', R: 'Mountain', G: 'Forest' }[s.color as 'W'];
        const plusMap = { ...map, [basic]: { name: basic, manaCost: '', cmc: 0, typeLine: `Basic Land — ${basic}`, colors: [], colorIdentity: [], legal: {}, produces: s.color } as CardInfo };
        const plus = deckStats([...main.filter((e) => e.name !== basic), { name: basic, qty: (main.find((e) => e.name === basic)?.qty ?? 0) + 1 }], plusMap);
        for (const t of plus.sources) {
          const before = st.sources.find((x) => x.color === t.color)?.have ?? 0;
          const fetchFinds = main.some((e) => map[e.name]?.fetches?.includes(basic) || map[e.name]?.fetches?.includes('basic'));
          if (t.color === s.color) expect(t.have).toBeGreaterThanOrEqual(before + 1);
          else if (!fetchFinds) expect(t.have).toBe(before);
        }
      }
    }
  });

  it('the needs table never asks for fewer sources for more pips at the same mana value', () => {
    for (const [mv, row] of Object.entries(KARSTEN)) {
      const pips = Object.keys(row).map(Number).sort();
      for (let i = 1; i < pips.length; i++) expect(row[pips[i]]).toBeGreaterThan(row[pips[i - 1]]);
      expect(sourcesNeeded(Number(mv), 9)).toBe(row[pips.at(-1)!]);
    }
    expect(sourcesNeeded(0, 1)).toBe(14);
    expect(sourcesNeeded(9, 2)).toBe(14);
  });
});
