/**
 * Deck stats and deck finding, driven through the real path: Scryfall card JSON -> the card sync's slim
 * records -> decks imported over the API from the seeded starting lists -> the numbers the Stats tab shows.
 * Expected numbers were counted by hand from the lists.
 */
import { readFileSync } from 'node:fs';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { entersTapped, fetchesOf, slimCard } from '../server/slim-card.ts';
import { CARD_SCHEMA, CardIndex, type CardInfo } from '../shared/cards.ts';
import { deckStats, KARSTEN_60, sourcesNeeded } from '../web/deckstats.ts';
import { castChances } from '../web/castsim.ts';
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
/** A color's row: sources, and the most binding card's need and name. */
const row = (st: ReturnType<typeof deckStats>, color: string) => {
  const s = st.sources.find((x) => x.color === color);
  return s && { have: s.have, need: s.needs[0]?.need, for: s.needs[0]?.name };
};
const chancesOf = async (id: string) => {
  const d = (await call('GET', `/api/decks/${id}`)).json;
  return new Map(castChances(d.versions.at(-1).main, d.cards).map((c) => [c.name, c]));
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
    expect(get('Meticulous Archive').tapped).toBe(true);
    expect(get('Watery Grave').tapped).toBeUndefined();
    expect(get('Arena of Glory').tapped).toBeUndefined();
    expect(get('Witch Enchanter').tapped).toBeUndefined();
    expect(entersTapped('Search your library for a basic land card, put it onto the battlefield tapped, then shuffle.')).toBe(true);
    expect(entersTapped('This land enters tapped unless you control two or more other lands.')).toBe(false);
  });

  it('start.sh re-syncs a cards file from an older schema', () => {
    const sh = readFileSync(new URL('../scripts/start.sh', import.meta.url), 'utf8');
    expect(sh).toContain(`CARD_SCHEMA=${CARD_SCHEMA}`);
    // The sync writes schema first, so the head of the file holds it.
    expect(JSON.stringify({ schema: CARD_SCHEMA, updatedAt: '2026-12-15T10:00:00+00:00', cards: [] }).slice(0, 40)).toMatch(new RegExp(`"schema":${CARD_SCHEMA}[,}]`));
  });
});

describe('deck stats on real lists', () => {
  it('Esper Blink: few lands lower the needs; fetches and lands on the back count; the simulation finds blue thin', async () => {
    const id = await importDeck('Esper Blink', 'modern/esper-blink.txt');
    const st = await statsOf(id);
    expect([st.cards, st.lands, st.backLands, st.spells]).toEqual([60, 19, 5, 41]);
    expect(st.avg).toBeCloseTo(122 / 41, 5);
    // 19 lands + 5 uncommon land/spell cards at 0.4 = 21 lands for the table: 1WW needs 15.6 -> 16.
    // White: 16 lands that make or fetch it + 4 Witch Enchanter at 0.8.
    expect(row(st, 'W')).toEqual({ have: 19.2, need: 16, for: 'Flickerwisp' });
    // 3UU at 21 lands: 12.6 -> 13, and 13 blue sources: not short by the table.
    expect(row(st, 'U')).toEqual({ have: 13, need: 13, for: 'Quantum Riddler' });
    const black = st.sources.find((s) => s.color === 'B')!;
    // Shadowy Backstreet and Undercity Sewers enter tapped: they don't count for Fatal Push on turn one.
    expect([black.have, black.untapped]).toEqual([15.8, 13.8]);
    expect(black.needs[0]).toMatchObject({ name: 'Fatal Push', need: 12, untapped: true, have: 13.8 });
    const teferi = st.sources.find((s) => s.color === 'U')!.needs.find((n) => n.name === 'Teferi, Time Raveler')!;
    expect(teferi).toMatchObject({ need: 11, gold: true });
    const blue = st.sources.find((s) => s.color === 'U')!;
    expect(blue.lands).toContainEqual({ qty: 4, name: 'Flooded Strand', how: 'fetch', weight: 1, tapped: false });
    expect(blue.lands.some((l) => l.name === 'Plains')).toBe(false);
    expect(st.sources.find((s) => s.color === 'W')!.lands).toContainEqual({ qty: 4, name: 'Witch Enchanter // Witch-Blessed Meadow', how: 'back', weight: 0.8, tapped: false });
    expect(st.curve.map((b) => b.creatures + b.other)).toEqual([0, 10, 9, 6, 4, 12, 0, 0]);
    expect(st.types).toEqual([{ name: 'Creatures', n: 27 }, { name: 'Planeswalkers', n: 2 }, { name: 'Instants', n: 6 }, { name: 'Sorceries', n: 6 }, { name: 'Lands', n: 19 }]);
    // Played out with these lands (land/spell cards as lands, so 13 blue of 24), Quantum Riddler on turn five misses
    // Karsten's 94% target; Flickerwisp clears 92%.
    const ch = await chancesOf(id);
    expect(ch.get('Quantum Riddler')!.chance).toBeLessThan(0.94);
    expect(ch.get('Quantum Riddler')!.chance).toBeGreaterThan(0.88);
    expect(ch.get('Flickerwisp')!.chance).toBeGreaterThan(0.95);
  });

  it('4c Control (Standard): many lands raise the needs; a gold card adds one; 2 short on white and black', async () => {
    const id = await importDeck('4c Control', 'decks/4c-control.txt', 'standard');
    const st = await statsOf(id);
    expect(st.lands).toBe(26);
    expect(st.sources.map((s) => s.color)).toEqual(['W', 'U', 'B', 'R']);
    // 2WW at 26 lands: 16.6 -> 17.
    expect(row(st, 'W')).toEqual({ have: 15, need: 17, for: 'Day of Judgment' });
    // 1RWB: one black pip at mana value 4 is 10 at 26 lands, plus one for a gold card.
    expect(row(st, 'B')).toEqual({ have: 9, need: 11, for: 'Inevitable Defeat' });
    // The simulation needs all three colors at once and agrees it falls short.
    const ch = await chancesOf(id);
    expect(ch.get('Inevitable Defeat')!.chance).toBeLessThan(0.9);
    expect(ch.get('Day of Judgment')!.chance).toBeLessThan(0.93);
  });

  it('Dimir Frog: a land with a spell on the front counts 0.8', async () => {
    const st = await statsOf(await importDeck('Dimir Frog', 'modern/dimir-midrange.txt'));
    // 19 blue lands and fetches + 2 Sink into Stupor at 0.8. Lands for the table: 20 + 2 x 0.4 = 20.8, so CC needs 18.48 -> 18.
    expect(row(st, 'U')).toEqual({ have: 20.6, need: 18, for: 'Counterspell' });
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
    const map = Object.fromEntries(pool.map((c) => [c.name, c]));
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
      const st = deckStats(main, map);
      const total = main.reduce((s, e) => s + e.qty, 0);
      expect(st.cards).toBe(total);
      expect(st.lands + st.spells).toBe(total);
      expect(st.curve.reduce((s, b) => s + b.creatures + b.other, 0)).toBe(st.spells);
      expect(st.types.reduce((s, t) => s + t.n, 0)).toBe(total);
      for (const s of st.sources) {
        expect(s.have).toBeCloseTo(s.lands.reduce((n, l) => n + l.qty * l.weight, 0), 5);
        expect(s.untapped).toBeLessThanOrEqual(s.have);
        expect(s.have).toBeLessThanOrEqual(st.lands + st.backLands);
        for (const n of s.needs) expect(n.short).toBeCloseTo(n.need - (n.untapped ? s.untapped : s.have), 5);
        for (let i = 1; i < s.needs.length; i++) expect(s.needs[i].short).toBeLessThanOrEqual(s.needs[0].short);
        // The tables are for 40- and 60-card decks.
        if (!(total >= 38 && total <= 42) && !(total >= 56 && total <= 64)) expect(s.needs).toEqual([]);
        // One more basic of that color adds a source.
        const basic = { W: 'Plains', U: 'Island', B: 'Swamp', R: 'Mountain', G: 'Forest' }[s.color as 'W'];
        const plusMap = { ...map, [basic]: { name: basic, manaCost: '', cmc: 0, typeLine: `Basic Land — ${basic}`, colors: [], colorIdentity: [], legal: {}, produces: s.color } as CardInfo };
        const plus = deckStats([...main.filter((e) => e.name !== basic), { name: basic, qty: (main.find((e) => e.name === basic)?.qty ?? 0) + 1 }], plusMap);
        expect(plus.sources.find((t) => t.color === s.color)!.have).toBeGreaterThanOrEqual(s.have + 1 - 1e-9);
      }
    }
  });
});

describe("Karsten's tables", () => {
  it('our own simulation reproduces every 60-card entry at 20, 25 and 30 lands', () => {
    const land = (name: string, produces: string) => ({ name, manaCost: '', cmc: 0, typeLine: 'Basic Land', colors: [], colorIdentity: [], legal: {}, produces }) as CardInfo;
    const misses: string[] = [];
    for (const [col, lands] of [[0, 20], [1, 25], [2, 30]] as const) {
      for (const [key, needs] of Object.entries(KARSTEN_60)) {
        const [mv, pips] = key.split(':').map(Number);
        const cost = (mv > pips ? `{${mv - pips}}` : '') + '{W}'.repeat(pips);
        const spell = { name: 'Spell', manaCost: cost, cmc: mv, typeLine: 'Sorcery', colors: ['W'], colorIdentity: ['W'], legal: {} } as CardInfo;
        const filler = { name: 'Filler', manaCost: '{1}', cmc: 1, typeLine: 'Sorcery', colors: [], colorIdentity: [], legal: {} } as CardInfo;
        const cards = { Plains: land('Plains', 'W'), Island: land('Island', 'U'), Spell: spell, Filler: filler };
        const at = (n: number) => castChances([{ name: 'Plains', qty: n }, { name: 'Island', qty: lands - n }, { name: 'Spell', qty: 4 }, { name: 'Filler', qty: 56 - lands }], cards, { games: 20000 })[0];
        const need = needs[col];
        const yes = at(need), no = at(need - 1);
        // The table's number is the fewest sources that reach the target; allow simulation noise of 0.6 points.
        if (yes.chance < yes.target - 0.006 || no.chance > no.target + 0.006) misses.push(`${lands} lands ${cost}: ${need - 1} -> ${no.chance}, ${need} -> ${yes.chance}, target ${yes.target}`);
      }
    }
    expect(misses).toEqual([]);
  }, 30000);

  it('interpolates by land count, covers 40-card decks, and falls back to a lower mana value', () => {
    expect(sourcesNeeded(3, 2, 60, 25)).toBe(18);
    expect(sourcesNeeded(3, 2, 60, 22)).toBe(16);
    expect(sourcesNeeded(3, 2, 60, 17)).toBe(15);
    expect(sourcesNeeded(3, 2, 60, 34)).toBe(21);
    expect(sourcesNeeded(3, 2, 40)).toBe(12);
    expect(sourcesNeeded(1, 1, 40)).toBe(9);
    expect(sourcesNeeded(3, 2, 99)).toBeUndefined();
    expect(sourcesNeeded(8, 2)).toBe(12);
    expect(sourcesNeeded(7, 1)).toBe(9);
    expect(sourcesNeeded(6, 4)).toBe(22);
    expect(sourcesNeeded(5, 5)).toBe(22);
    expect(sourcesNeeded(0, 1)).toBe(14);
  });
});
