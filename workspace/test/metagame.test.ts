import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import type { ReaderClient } from '../server/events.ts';
import { VidereCache } from '../server/metagame.ts';
import type { MetaRefresh } from '../server/meta.ts';
import { Store } from '../server/store.ts';
import { buildRows, mergeMatchups, parseNumbers, windows, type MetaName } from '../shared/metagame.ts';
import type { Deck } from '../shared/model.ts';
import { cards } from './fixtures.ts';

// The Metagame page: MTGO numbers from the Videre Project, the kept MTGGoldfish page, numbers the
// team adds, and matching each site's deck names to ours. Videre numbers are from Dec 15 2026.

/** A Videre metagame row as the API sends it: shares and win rates as strings. */
const row = (id: number | null, archetype: string, count: number, pct: number, matches = 0, wr = 0) => ({
  id, archetype, count, percentage: `${pct.toFixed(2)}%`, match_count: matches, match_winrate: `${wr.toFixed(2)}%`, match_ci: '±5.00%', game_count: matches * 2, game_winrate: '50.00%', game_ci: '±3.00%',
});
const list = (data: unknown[]) => JSON.stringify({ parameters: { format: 'Standard' }, meta: { row_count: data.length }, data });

// Dec 1–14
const NOW = [row(28198, '4c Control', 69, 12.32), row(29469, 'Azorius Momo', 56, 10.0), row(28136, 'Mono-Green Landfall', 38, 6.79), row(30580, '4c Sacrifice', 34, 6.07),
  row(28146, 'Lifegain', 32, 5.71), row(28086, 'Dimir Midrange', 25, 4.46), row(null, 'UR', 20, 3.57), row(28418, 'Selesnya Aggro', 15, 2.68), row(29470, 'Selesnya Counters', 6, 1.07), row(null, 'WBRG', 2, 0.36)];
// Nov 17–30
const BEFORE = [row(28198, '4c Control', 52, 9.65), row(29469, 'Azorius Momo', 51, 9.46), row(28418, 'Selesnya Aggro', 44, 8.16), row(28136, 'Mono-Green Landfall', 29, 5.38), row(28146, 'Lifegain', 15, 2.78)];
// Last 30 days, with match win rates
const MONTH = [row(28198, '4c Control', 126, 10.01, 566, 56.54), row(29469, 'Azorius Momo', 113, 8.98, 495, 55.35), row(28418, 'Selesnya Aggro', 76, 6.04, 345, 48.12),
  row(28136, 'Mono-Green Landfall', 74, 5.88, 342, 54.09), row(28086, 'Dimir Midrange', 63, 5.0, 306, 49.67), row(null, 'UR', 42, 3.34, 200, 50), row(29470, 'Selesnya Counters', 10, 0.8, 55, 60)];
const EVENTS = [
  { id: -1708990874, name: 'Standard League', date: '2026-12-15T00:00:00.000Z', format: 'Standard', kind: 'League', rounds: 5, players: 4 },
  { id: 12861771, name: 'Standard Challenge 32', date: '2026-12-14T00:00:00.000Z', format: 'Standard', kind: 'Challenge', rounds: 7, players: 66 },
  { id: 12861722, name: 'Standard Showcase Qualifier', date: '2026-12-12T00:00:00.000Z', format: 'Standard', kind: 'Showcase', rounds: 5, players: 31 },
];
const CHALLENGE = [row(28198, '4c Control', 4, 12.5), row(29469, 'Azorius Momo', 4, 12.5), row(30304, 'Jund Sacrifice', 3, 9.38), row(28418, 'Selesnya Aggro', 1, 3.13), row(29470, 'Selesnya Counters', 1, 3.13)];
const SHOWCASE = [row(29469, 'Azorius Momo', 6, 19.35), row(28198, '4c Control', 5, 16.13)];
const matchups = (archetype: string, rows: [string, number, number][]) => JSON.stringify({ data: [{ id: 1, archetype, matchups: rows.map(([a, n, wr]) => ({ id: 2, archetype: a, match_count: n, match_winrate: `${wr}%`, match_ci: '±9%' })) }] });
const MATCHUPS: Record<string, string> = {
  'Selesnya Aggro': matchups('Selesnya Aggro', [['4c Control', 30, 40], ['Azorius Momo', 20, 50], ['UR', 10, 70]]),
  'Selesnya Counters': matchups('Selesnya Counters', [['4c Control', 10, 70], ['Mono-Green Landfall', 4, 25]]),
};

let fetched: string[];
let videreDown: boolean;
const fetchText = async (url: string) => {
  fetched.push(url);
  if (url.startsWith('https://api.videreproject.com')) {
    if (videreDown) throw new Error('HTTP 503');
    const u = new URL(url);
    if (u.pathname === '/events/standard') return list(EVENTS);
    if (u.pathname.startsWith('/matchups/')) return MATCHUPS[u.searchParams.get('archetype')!] ?? list([]);
    if (u.pathname === '/metagame/standard') {
      const ev = u.searchParams.get('event_id');
      if (ev === '12861771') return list(CHALLENGE);
      if (ev === '12861722') return list(SHOWCASE);
      const from = u.searchParams.get('min_date');
      if (from === '2026-12-01') return list(NOW);
      if (from === '2026-11-17') return list(BEFORE);
      if (!from) return list(MONTH);
    }
    return list([]);
  }
  throw new Error(`unexpected ${url}`);
};

let app: ReturnType<typeof createApp>;
let store: Store;
type Jar = { cookie: string };
const sam: Jar = { cookie: '' }; // first profile: admin
const ana: Jar = { cookie: '' };
const call = async (jar: Jar | null, method: string, path: string, body?: unknown) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar?.cookie ? { cookie: jar.cookie } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc && jar) jar.cookie = sc.split(';')[0];
  return { status: res.status, json: await res.json() as any };
};
const deck = (name: string, over: Partial<Deck> = {}): Deck => store.put<Deck>('decks', { id: name.toLowerCase().replace(/\W+/g, '-'), name, format: 'standard', kind: 'gauntlet', createdAt: '2026-12-01', ...over });

let reply: Record<string, unknown>;
let sent: any[];
const client = {
  beta: { messages: { create: async (params: any) => { sent.push(params); return { model: params.model, stop_reason: 'end_turn', usage: { input_tokens: 1500, output_tokens: 200 }, content: [{ type: 'text', text: JSON.stringify(reply) }] }; } } },
} as unknown as ReaderClient;

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-12-15T12:00:00Z'));
  for (const j of [sam, ana]) j.cookie = '';
  fetched = []; sent = []; videreDown = false;
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret', auth: { publicUrl: 'https://ws.test' }, meta: { fetchText }, events: { client } });
  for (const [jar, name] of [[sam, 'Sam'], [ana, 'Ana']] as const) {
    expect((await call(jar, 'POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  }
  deck('4c Control', { kind: 'ours', focus: true, fieldShare: 0.105, metaSlug: 'standard-4c-control-woe' });
  deck('Azorius Momo', { focus: true });
  deck('Mono-Green Landfall');
  deck('Selesnya Michelangelo', { focus: true });
  deck('Dimir Midrange', { focus: true });
  deck('Lifegain', { archived: true });
  deck('Izzet Prowess', { format: 'modern' });
});
afterEach(() => vi.useRealTimers());

const rowOf = (json: any, name: string) => json.rows.find((r: any) => r.name === name);

describe('the Metagame table', () => {
  it('puts MTGO shares, the change, win rates and the latest Challenge on our decks', async () => {
    const { status, json } = await call(ana, 'GET', '/api/metagame?format=standard');
    expect(status).toBe(200);
    expect(json.windows).toEqual({ now: { from: '2026-12-01', to: '2026-12-14' }, before: { from: '2026-11-17', to: '2026-11-30' } });
    const c4 = rowOf(json, '4c Control');
    expect(c4).toMatchObject({ focus: true, mtgo: 0.1232, mtgoBefore: 0.0965, challenge: 4 });
    expect(c4.winrate.n).toBe(566);
    expect(c4.winrate.p).toBeCloseTo(320 / 566, 4);
    expect(c4.winrate.lo).toBeLessThan(c4.winrate.p);
    // Archived and other-format decks have no row.
    expect(json.rows.map((r: any) => r.name).sort()).toEqual(['4c Control', 'Azorius Momo', 'Dimir Midrange', 'Mono-Green Landfall', 'Selesnya Michelangelo']);
    // No name for Selesnya Michelangelo yet, so its MTGO numbers are with the unmatched ones.
    expect(rowOf(json, 'Selesnya Michelangelo').mtgo).toBeUndefined();
    // The badge counts unmatched names at 1% or more (4c Sacrifice, Lifegain's archived deck, UR, Selesnya Aggro,
    // Selesnya Counters at 1.07%), not WBRG at 0.36%.
    expect(json.unmatched).toBe(5);
    expect(json.challenge).toEqual({ name: 'Standard Challenge 32', date: '2026-12-14', players: 66, lists: 13 });
    // Leagues are left out of recent events.
    expect(json.events.map((e: any) => e.name)).toEqual(['Standard Challenge 32', 'Standard Showcase Qualifier']);
    expect(json.events[0].top[0]).toMatchObject({ label: '4c Control', deckId: '4c-control', count: 4 });
  });

  it('adds up two MTGO names matched to one deck, and the change and win rate follow', async () => {
    for (const label of ['Selesnya Aggro', 'Selesnya Counters']) {
      expect((await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'mtgo', label, deckId: 'selesnya-michelangelo' })).status).toBe(200);
    }
    const { json } = await call(ana, 'GET', '/api/metagame?format=standard');
    const sm = rowOf(json, 'Selesnya Michelangelo');
    expect(sm.mtgo).toBeCloseTo(0.0375, 6);
    expect(sm.mtgoBefore).toBeCloseTo(0.0816, 6);
    expect(sm.challenge).toBe(2);
    expect(sm.winrate.n).toBe(400);
    expect(sm.names.mtgo).toEqual(['Selesnya Aggro', 'Selesnya Counters']);
  });

  it('uses the kept MTGGoldfish page, with deck links and names set by hand', async () => {
    // Before any refresh kept a page, the deck's stored share shows.
    expect(rowOf((await call(ana, 'GET', '/api/metagame?format=standard')).json, '4c Control').goldfish).toBe(0.105);
    store.put<MetaRefresh>('metaRefreshes', { id: 'r1', format: 'standard', at: '2026-12-14T00:00:00Z', total: 1300, updated: 3, added: [], dropped: [], skipped: [], page: [
      { name: '4c Control', slug: 'standard-4c-control-woe', share: 0.104, decks: 139 },
      { name: 'Selesnya Aggro', slug: 'standard-selesnya-aggro', share: 0.057, decks: 70 },
      { name: 'Jeskai Control', slug: 'standard-jeskai-control', share: 0.011, decks: 14 },
    ] });
    await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'goldfish', label: 'Selesnya Aggro', deckId: 'selesnya-michelangelo' });
    const { json } = await call(ana, 'GET', '/api/metagame?format=standard');
    expect(json.goldfish).toEqual({ at: '2026-12-14T00:00:00Z' });
    expect(rowOf(json, '4c Control').goldfish).toBe(0.104);
    expect(rowOf(json, 'Selesnya Michelangelo').goldfish).toBe(0.057);
    expect(json.other.goldfish).toBeCloseTo(0.011, 6);
  });

  it('still shows the page when the Videre Project is down, and serves the last numbers it had', async () => {
    videreDown = true;
    const down = (await call(ana, 'GET', '/api/metagame?format=standard')).json;
    expect(down.mtgoError).toMatch(/Videre/);
    expect(rowOf(down, '4c Control')).toMatchObject({ goldfish: 0.105 });
    expect(rowOf(down, '4c Control').mtgo).toBeUndefined();
  });

  it('refuses formats with no numbers', async () => {
    expect((await call(ana, 'GET', '/api/metagame?format=limited')).status).toBe(400);
  });
});

describe('Videre cache', () => {
  it('fetches each address once while fresh, and keeps old data when a later fetch fails', async () => {
    let t = 0, n = 0, fail = false;
    const cache = new VidereCache(async () => { n++; if (fail) throw new Error('down'); return '{"data":[1]}'; }, () => t);
    await Promise.all([cache.get('/a'), cache.get('/a')]);
    expect(n).toBe(1);
    t += 4 * 3_600_000; fail = true;
    expect(await cache.get('/a')).toEqual({ data: [1] });
    expect(n).toBe(2);
    // Waits before asking again after a failure.
    await cache.get('/a');
    expect(n).toBe(2);
    await expect(cache.get('/b')).rejects.toThrow('down');
  });
});

describe('one deck: best and worst matchups', () => {
  it('merges the deck’s MTGO names and maps opponents to our decks', async () => {
    for (const label of ['Selesnya Aggro', 'Selesnya Counters']) await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'mtgo', label, deckId: 'selesnya-michelangelo' });
    const { json } = await call(ana, 'GET', '/api/metagame/deck/selesnya-michelangelo?format=standard');
    expect(json.names).toEqual(['Selesnya Aggro', 'Selesnya Counters']);
    const vs4c = json.opponents.find((o: any) => o.label === '4c Control');
    expect(vs4c).toMatchObject({ deckId: '4c-control', rate: { n: 40 } });
    expect(vs4c.rate.p).toBeCloseTo(19 / 40, 6);
    expect(json.opponents.find((o: any) => o.label === 'UR').deckId).toBeUndefined();
  });
});

describe('deck names', () => {
  it('lists names per deck and the ones nobody matched; counting one as other takes it off the list', async () => {
    let { json } = await call(ana, 'GET', '/api/metagame/names?format=standard');
    expect(json.decks.find((d: any) => d.name === 'Azorius Momo').names).toEqual({ mtgo: ['Azorius Momo'] });
    expect(json.unmatched.map((u: any) => u.label)).toEqual(['Selesnya Aggro', 'UR', 'Selesnya Counters']);
    await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'mtgo', label: 'UR', other: true });
    ({ json } = await call(ana, 'GET', '/api/metagame/names?format=standard'));
    expect(json.unmatched.map((u: any) => u.label)).toEqual(['Selesnya Aggro', 'Selesnya Counters']);
    expect(json.other).toEqual([{ site: 'mtgo', label: 'UR' }]);
    // Clearing goes back to matching by name.
    await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'mtgo', label: 'UR', clear: true });
    expect((await call(ana, 'GET', '/api/metagame/names?format=standard')).json.other).toEqual([]);
  });

  it('refuses a deck from another format', async () => {
    expect((await call(ana, 'PUT', '/api/metagame/names', { format: 'standard', site: 'mtgo', label: 'X', deckId: 'izzet-prowess' })).status).toBe(400);
  });
});

describe('numbers the team adds', () => {
  it('saves Arena numbers, remembers the names picked, and fills them in next time', async () => {
    const rows = parseNumbers('Azorius Momo 14.2%\nSelesnya Offense 9.8%\nMono-Green Landfall 7.5%\nRakdos Discard 2.0%');
    const guess = (await call(ana, 'POST', '/api/metagame/names/guess', { format: 'standard', site: 'arena', labels: rows.map((r) => r.name) })).json;
    expect(guess.map((g: any) => g.match?.deckId ?? null)).toEqual(['azorius-momo', null, 'mono-green-landfall', null]);
    const r = await call(ana, 'POST', '/api/metagame/numbers', { format: 'standard', kind: 'arena', title: 'Arena ladder, Diamond+', date: '2026-12-14', rows,
      names: [{ label: 'Selesnya Offense', deckId: 'selesnya-michelangelo' }, { label: 'Rakdos Discard', other: true }, { label: 'Azorius Momo', deckId: 'azorius-momo' }] });
    expect(r.status).toBe(201);
    // A pick that matches by name anyway is not stored.
    expect(store.all<MetaName>('metaNames').map((n) => n.label).sort()).toEqual(['Rakdos Discard', 'Selesnya Offense']);
    const again = (await call(ana, 'POST', '/api/metagame/names/guess', { format: 'standard', site: 'arena', labels: ['selesnya offense'] })).json;
    expect(again[0].match).toEqual({ deckId: 'selesnya-michelangelo', how: 'set' });
    // A name matched for the Arena ladder doesn't carry to MTGO.
    expect((await call(ana, 'POST', '/api/metagame/names/guess', { format: 'standard', site: 'mtgo', labels: ['Selesnya Offense'] })).json[0].match).toBeNull();
    const page = (await call(ana, 'GET', '/api/metagame?format=standard')).json;
    expect(page.arena).toMatchObject({ title: 'Arena ladder, Diamond+', date: '2026-12-14', by: 'Ana' });
    expect(rowOf(page, 'Selesnya Michelangelo').arena).toBeCloseTo(0.098, 6);
    expect(page.other.arena).toBeCloseTo(0.02, 6);
  });

  it('shows paper events with MTGO events and reads in their own list; only the adder or an admin removes them', async () => {
    const ev = (await call(sam, 'POST', '/api/metagame/numbers', { format: 'standard', kind: 'event', title: 'RCQ Hartford', date: '2026-12-13', players: 40, rows: parseNumbers('4c Control - 6\nAzorius Momo - 5\nBoros Pixie - 2') })).json;
    await call(ana, 'POST', '/api/metagame/numbers', { format: 'standard', kind: 'read', title: 'Standard after the ban', author: 'Frank Karsten', link: 'https://example.com/read', date: '2026-12-10', note: 'Momo is the deck to beat.', rows: [] });
    const page = (await call(ana, 'GET', '/api/metagame?format=standard')).json;
    expect(page.events.map((e: any) => e.name)).toEqual(['Standard Challenge 32', 'RCQ Hartford', 'Standard Showcase Qualifier']);
    expect(page.events[1]).toMatchObject({ source: 'team', players: 40, lists: 13, by: 'Sam' });
    expect(page.events[1].top[0]).toMatchObject({ label: '4c Control', deckId: '4c-control', count: 6 });
    expect(page.reads).toHaveLength(1);
    expect(page.reads[0]).toMatchObject({ author: 'Frank Karsten', note: 'Momo is the deck to beat.' });
    expect((await call(ana, 'DELETE', `/api/metagame/numbers/${ev.id}`)).status).toBe(403);
    expect((await call(sam, 'DELETE', `/api/metagame/numbers/${ev.id}`)).status).toBe(200);
  });

  it('checks what it saves', async () => {
    const post = (b: object) => call(ana, 'POST', '/api/metagame/numbers', { format: 'standard', kind: 'arena', title: 'x', date: '2026-12-14', rows: [{ name: 'A', share: 0.1 }], ...b });
    expect((await post({ kind: 'bogus' })).status).toBe(400);
    expect((await post({ title: '' })).status).toBe(400);
    expect((await post({ date: 'Dec 14' })).status).toBe(400);
    expect((await post({ rows: [] })).status).toBe(400);
    expect((await post({ link: 'javascript:alert(1)' })).status).toBe(400);
    expect((await post({ format: 'limited' })).status).toBe(400);
    expect((await call(null, 'POST', '/api/metagame/numbers', {})).status).toBe(401);
  });

  it('reads a screenshot into rows within the reading limits', async () => {
    reply = { title: 'Arena Diamond', date: '2026-12-14', rows: [{ name: 'Azorius Momo', share: 14.2, count: 0 }, { name: 'Junk', share: 0, count: 0 }] };
    const png = `data:image/png;base64,${Buffer.from('fake').toString('base64')}`;
    const r = await call(ana, 'POST', '/api/metagame/read', { image: png });
    expect(r.status).toBe(200);
    expect(r.json).toEqual({ title: 'Arena Diamond', date: '2026-12-14', rows: [{ name: 'Azorius Momo', share: 0.142 }] });
    expect(sent[0].messages[0].content[0]).toMatchObject({ type: 'image' });
    expect(store.all<any>('eventReads')).toMatchObject([{ player: 'Ana', source: 'numbers', ok: true }]);
    await call(sam, 'PUT', '/api/admin/events-reading', { perPersonDaily: 1 });
    expect((await call(ana, 'POST', '/api/metagame/read', { image: png })).status).toBe(429);
  });
});

describe('pasting numbers', () => {
  it('reads shares, counts, ranks and names that start with a number', () => {
    expect(parseNumbers([
      '1. 4c Control 10.5% (139)', 'Azorius Momo\t8.9%', '12.0% Jund Sacrifice', 'Boros Pixie - 4', '3 Lifegain', 'Mono-Red Aggro: 2', 'just a heading', '', 'azorius momo 1.1%',
    ].join('\n'))).toEqual([
      { name: '4c Control', share: 0.105 }, { name: 'Azorius Momo', share: 0.1 }, { name: 'Jund Sacrifice', share: 0.12 },
      { name: 'Boros Pixie', count: 4 }, { name: 'Lifegain', count: 3 }, { name: 'Mono-Red Aggro', count: 2 },
    ]);
  });
});

describe('pure parts', () => {
  it('windows are the two weeks before today and the two before those', () => {
    expect(windows('2026-03-01')).toEqual({ now: { from: '2026-02-15', to: '2026-02-28' }, before: { from: '2026-02-01', to: '2026-02-14' } });
  });
  it('a name set to a deck that was archived falls back to matching by name', () => {
    const decks = [{ id: 'a', name: 'UR', format: 'standard', kind: 'gauntlet', archived: true, createdAt: '' }, { id: 'b', name: 'Izzet', format: 'standard', kind: 'gauntlet', createdAt: '' }] as Deck[];
    const names: MetaName[] = [{ id: 'standard:mtgo:ur', format: 'standard', site: 'mtgo', label: 'UR', deckId: 'a', at: '' }];
    const out = buildRows({ format: 'standard', decks, names, now: [{ id: null, archetype: 'UR', count: 3, share: 0.03, matches: 0, winrate: 0 }] });
    expect(out.rows).toHaveLength(1);
    expect(out.unmatched).toEqual([{ site: 'mtgo', label: 'UR', share: 0.03, where: 'MTGO' }]);
    expect(mergeMatchups('standard', decks, names, [[{ archetype: 'Izzet', matches: 10, winrate: 0.5 }]])[0]).toMatchObject({ label: 'Izzet', deckId: 'b' });
  });
});
