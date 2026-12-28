import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { manualWait, parseMetagame, planRefresh, weeklyDue, type MetaRefresh } from '../server/meta.ts';
import type { Deck } from '../shared/model.ts';
import { cards, izzet } from './fixtures.ts';

/** One archetype tile, as MTGGoldfish's metagame page draws it. */
const tile = (slug: string, name: string, pct: number, n: number) => `<div class='archetype-tile' id='x'>
<div class='archetype-tile-title'>
<span class='deck-price-online'>
<a href="/archetype/${slug}#online">${name}</a>
</span>
<span class='deck-price-paper'>
<a href="/archetype/${slug}#paper">${name}</a>
</span>
</div>
<div class='archetype-tile-statistic-value'>
${pct}%
<span class='archetype-tile-statistic-value-extra-data'>
(${n})
</span>
</div></div>`;
const page = (tiles: [string, string, number, number][]) => `<html>${tiles.map((t) => tile(...t)).join('\n')}</html>`;
const deck = (over: Partial<Deck>): Deck => ({ id: over.name!, format: 'standard', kind: 'gauntlet', createdAt: '2026-12-01', ...over } as Deck);

describe('parsing and matching', () => {
  it('reads name, slug, share and count from each tile', () => {
    expect(parseMetagame(page([['standard-4c-control-woe', '4c Control', 10.5, 139], ['standard-boros-momo', 'Boros Momo', 2.8, 37]]))).toEqual([
      { slug: 'standard-4c-control-woe', name: '4c Control', share: 0.105, decks: 139 },
      { slug: 'standard-boros-momo', name: 'Boros Momo', share: 0.028, decks: 37 },
    ]);
  });

  it('reads the page with double-quoted attributes too', () => {
    const html = page([['modern-goryo-s-vengeance', "Goryo&#39;s Vengeance", 4, 58]]).replaceAll("'", '"');
    expect(parseMetagame(html)).toEqual([{ slug: 'modern-goryo-s-vengeance', name: "Goryo's Vengeance", share: 0.04, decks: 58 }]);
  });

  it('matches by earlier slug, then starting-list link, then name; clears only matched decks; adds big new archetypes', () => {
    const decks = [
      deck({ name: 'Boros Pixie', fieldShare: 0.03 }), // starting list came from Boros Momo
      deck({ name: '4c Control', kind: 'ours', fieldShare: 0.098 }), // by name
      deck({ name: 'Old Thing', metaSlug: 'standard-old-thing', fieldShare: 0.02 }), // left the page
      deck({ name: 'Brew', fieldShare: 0.01 }), // typed by hand, never matched: kept
      deck({ name: 'Modern Deck', format: 'modern', fieldShare: 0.05 }),
    ];
    const p = planRefresh(decks, 'standard', parseMetagame(page([
      ['standard-4c-control-woe', '4c Control', 10.5, 139], ['standard-boros-momo', 'Boros Momo', 2.8, 37],
      ['standard-new-hotness', 'New Hotness', 3.1, 40], ['standard-tiny', 'Tiny', 0.4, 5],
    ])), new Map([['standard:boros pixie', 'https://www.mtggoldfish.com/archetype/standard-boros-momo'], ['modern:4c control', 'https://www.mtggoldfish.com/archetype/modern-4c']]));
    expect(p.updates).toEqual([{ deckId: 'Boros Pixie', share: 0.028, slug: 'standard-boros-momo' }, { deckId: '4c Control', share: 0.105, slug: 'standard-4c-control-woe' }]);
    expect(p.dropped.map((d) => d.name)).toEqual(['Old Thing']);
    expect(p.adds.map((a) => a.name)).toEqual(['New Hotness']);
  });

  it('follows an archetype whose link changed to a name no other deck holds', () => {
    const decks = [
      deck({ name: 'Izzet Mission', metaSlug: 'standard-izzet-mission-woe', fieldShare: 0.04 }),
      deck({ name: 'Lifegain', metaSlug: 'standard-lifegain-woe', fieldShare: 0.04 }),
      // Holds the new slug by link, so the name rule can't hand it to Lifegain.
      deck({ name: 'Orzhov Lifegain', metaSlug: 'standard-lifegain-ecl', fieldShare: 0.02 }),
    ];
    const p = planRefresh(decks, 'standard', parseMetagame(page([
      ['standard-izzet-mission-ecl', 'Izzet Mission', 3.9, 50], ['standard-lifegain-ecl', 'Lifegain', 4.3, 55],
    ])));
    expect(p.updates).toEqual([
      { deckId: 'Orzhov Lifegain', share: 0.043, slug: 'standard-lifegain-ecl' },
      { deckId: 'Izzet Mission', share: 0.039, slug: 'standard-izzet-mission-ecl' },
    ]);
    expect(p.dropped.map((d) => d.name)).toEqual(['Lifegain']);
    expect(p.adds).toEqual([]);
  });

  it('limits manual runs to one a day and weekly runs to one a week', () => {
    const last = { at: '2026-12-15T00:00:00Z' } as MetaRefresh;
    expect(manualWait(undefined)).toBe(0);
    expect(manualWait(last, Date.parse('2026-12-15T23:00:00Z'))).toBe(3_600_000);
    expect(manualWait(last, Date.parse('2026-12-16T00:00:01Z'))).toBe(0);
    expect(weeklyDue(last, Date.parse('2026-12-21T00:00:00Z'))).toBe(false);
    expect(weeklyDue(last, Date.parse('2026-12-22T00:00:00Z'))).toBe(true);
  });
});

describe('refresh route', () => {
  let app: ReturnType<typeof createApp>;
  let store: Store;
  const fetched: string[] = [];
  const pages: Record<string, string> = {
    '/metagame/standard/full': page([
      ['standard-izzet', 'Izzet', 12, 100], ['standard-a', 'A', 0.5, 1], ['standard-b', 'B', 0.5, 1], ['standard-c', 'C', 0.5, 1],
      ['standard-new-hotness', 'New Hotness', 5, 40],
    ]),
    '/archetype/standard-new-hotness': '<a href="/deck/download/123">Download</a>',
    '/deck/download/123': izzet,
  };
  const call = async (method: string, path: string, body?: unknown, admin = true) => {
    const res = await app.request(path, { method, headers: { 'content-type': 'application/json', ...(admin ? { authorization: 'Bearer adm' } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
    return { status: res.status, json: await res.json() as any };
  };
  beforeEach(() => {
    fetched.length = 0;
    store = new Store(':memory:');
    app = createApp({
      store, cards, teamPassword: 'team', auth: { adminToken: 'adm' },
      meta: { fetchText: async (url) => { fetched.push(url); const p = pages[new URL(url).pathname]; if (p === undefined) throw new Error('404'); return p; } },
    });
  });

  it('updates shares, adds new archetypes unpinned with their list, and then waits a day', async () => {
    const ours = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    expect((await call('POST', '/api/admin/meta-refresh', { format: 'standard' }, false)).status).toBe(401);
    const r = await call('POST', '/api/admin/meta-refresh', { format: 'standard' });
    expect(r.status).toBe(200);
    expect(r.json).toMatchObject({ updated: 1, added: ['New Hotness'], dropped: [], skipped: [] });
    const decks = (await call('GET', '/api/decks')).json;
    expect(decks.find((d: any) => d.id === ours.deck.id)).toMatchObject({ fieldShare: 0.12, metaSlug: 'standard-izzet' });
    const hot = decks.find((d: any) => d.name === 'New Hotness');
    expect(hot).toMatchObject({ focus: false, fieldShare: 0.05, kind: 'gauntlet' });
    expect(hot.latest.number).toBe(1);
    // The page is kept for the Metagame page's MTGGoldfish column, but not sent back here.
    expect(r.json.page).toBeUndefined();
    expect(store.all<MetaRefresh>('metaRefreshes')[0].page?.map((a) => a.name)).toContain('New Hotness');
    expect((await call('POST', '/api/admin/meta-refresh', { format: 'standard' })).status).toBe(429);
    const last = (await call('GET', '/api/meta-refresh?format=standard')).json;
    expect(last.wait).toBeGreaterThan(0);
    expect(last.last.page).toBeUndefined();
    expect((await call('POST', '/api/admin/meta-refresh', { format: 'limited' })).status).toBe(400);
  });

  it('keeps edits made while the lists download, and writes only shares', async () => {
    const ours = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const gone = (await call('POST', '/api/decks', { name: 'Gone', kind: 'gauntlet', text: izzet.replace('4 Play with Fire', '4 Negate') })).json;
    store.put('decks', { ...store.get<any>('decks', gone.deck.id), metaSlug: 'standard-gone', fieldShare: 0.03 });
    store.put('decks', { ...store.get<any>('decks', ours.deck.id), metaSlug: 'standard-izzet' });
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    app = createApp({
      store, cards, teamPassword: 'team', auth: { adminToken: 'adm' },
      meta: { fetchText: async (url) => { if (url.includes('/deck/download/')) await gate; return pages[new URL(url).pathname]; } },
    });
    const running = call('POST', '/api/admin/meta-refresh', { format: 'standard' });
    await new Promise((r) => setTimeout(r, 20));
    // While the new archetype's list downloads, a teammate renames and pins both decks.
    await call('PATCH', `/api/decks/${ours.deck.id}`, { name: 'Izzet Tempo', focus: true });
    await call('PATCH', `/api/decks/${gone.deck.id}`, { name: 'Gone Deck', focus: true });
    release();
    const r = await running;
    expect(r.status).toBe(200);
    const after = (id: string) => store.get<any>('decks', id);
    expect(after(ours.deck.id)).toMatchObject({ name: 'Izzet Tempo', focus: true, fieldShare: 0.12, metaSlug: 'standard-izzet' });
    expect(after(gone.deck.id)).toMatchObject({ name: 'Gone Deck', focus: true, metaSlug: 'standard-gone' });
    expect(after(gone.deck.id).fieldShare).toBeUndefined();
    expect(r.json.dropped).toEqual(['Gone Deck']);
  });

  it('writes nothing when the page cannot be read', async () => {
    pages['/metagame/standard/full'] = '<html>redesigned</html>';
    const r = await call('POST', '/api/admin/meta-refresh', { format: 'standard' });
    expect(r.status).toBe(502);
    expect(store.all('metaRefreshes')).toEqual([]);
  });
});

// MTGGoldfish can't be read: shares, new decks and newer lists come from MTGO (the Videre Project).
describe('from MTGO', () => {
  const TODAY = '2026-12-28';
  let app: ReturnType<typeof createApp>;
  let store: Store;
  let decklists: any[], standings: any[], down: boolean, asked: string[];
  const share = (id: number | null, archetype: string, count: number, pct: number) => ({ id, archetype, count, percentage: `${pct}%`, match_count: 0, match_winrate: '0%' });
  let rows: ReturnType<typeof share>[];
  const card = (name: string, quantity: number, id = 1) => ({ id, name, quantity });
  /** A legal Modern list as Videre sends it: two printings of Island, and a split card with one slash. */
  const list = (id: number, date: string, player: string, archetype: string, spell = 'Opt') => ({
    id, player, date: `${date}T00:00:00.000Z`, archetype, event_name: 'Modern Challenge 32', event_type: 'Challenge',
    mainboard: [card('Fire/Ice', 4), card(spell, 4), card('Monastery Swiftspear', 4), card('Island', 20, 2), card('Island', 6, 3), card('Mountain', 22)],
    sideboard: [card('Negate', 4), card('Abrade', 4), card('Island', 7)],
  });
  const place = (deck_id: number, rank: number | null, record: string) => ({ deck_id, rank, record });
  const call = async (method: string, path: string, body?: unknown) => {
    const res = await app.request(path, { method, headers: { 'content-type': 'application/json', authorization: 'Bearer adm' }, body: body === undefined ? undefined : JSON.stringify(body) });
    return { status: res.status, json: await res.json() as any };
  };
  const add = (name: string, over: Partial<Deck>, text = izzet, notes = 'Starting list: test.') => {
    const d = store.put<Deck>('decks', deck({ id: name.toLowerCase().replace(/\W+/g, '-'), name, format: 'modern', focus: false, ...over }));
    const cardsOf = (t: string) => t.split('\n').filter(Boolean).map((l) => ({ name: l.replace(/^\d+ /, ''), qty: parseInt(l, 10) }));
    const [main, side] = text.split('\n\n').map(cardsOf);
    store.put('versions', { id: `${d.id}-v1`, deckId: d.id, number: 1, hash: `h-${d.id}`, main, side, notes, source: 'mtgo', createdAt: '2026-12-15T09:00:00Z' });
    return d;
  };
  const refresh = () => call('POST', '/api/admin/meta-refresh', { format: 'modern' });
  const named = (name: string) => store.all<Deck>('decks').find((d) => d.name === name);

  beforeEach(() => {
    store = new Store(':memory:');
    decklists = []; standings = []; down = false; asked = [];
    rows = [share(1, 'Boros Energy', 217, 12.1), share(2, 'Dimir Midrange', 101, 5.63), share(null, 'WU', 92, 5.13), share(3, 'Tiny', 3, 0.2), share(4, 'Affinity', 50, 3)];
    app = createApp({
      store, cards, teamPassword: 'team', auth: { adminToken: 'adm' },
      meta: { today: () => TODAY, fetchText: async (url) => {
        if (!url.startsWith('https://api.videreproject.com/')) return '<html><title>Just a moment...</title></html>';
        asked.push(url);
        if (down) throw new Error('HTTP 503');
        const u = new URL(url);
        const a = u.searchParams.get('archetype');
        if (u.pathname === '/metagame/modern') return JSON.stringify({ data: rows });
        if (u.pathname === '/decks/modern') return JSON.stringify({ data: decklists.filter((d) => d.archetype === a && d.date.slice(0, 10) >= u.searchParams.get('min_date')!) });
        if (u.pathname === '/standings/modern') return JSON.stringify({ data: standings });
        throw new Error('404');
      } },
    });
    add('Boros Energy', { fieldShare: 0.146 });
    add('Dimir Frog', { fieldShare: 0.051, metaSlug: 'modern-dimir-midrange' });
    add('Affinity', { fieldShare: 0.078 });
    add('Old Deck', { fieldShare: 0.02, metaSlug: 'modern-old-deck' });
  });

  it('updates shares, knows Dimir Frog as MTGO’s Dimir Midrange, and clears none', async () => {
    const r = await refresh();
    expect(r.status).toBe(200);
    expect(r.json).toMatchObject({ source: 'mtgo', updated: 3, added: [], dropped: [], skipped: [] });
    expect(['Boros Energy', 'Dimir Frog', 'Affinity', 'Old Deck'].map((n) => named(n)!.fieldShare)).toEqual([0.121, 0.0563, 0.03, 0.02]);
    expect(named('Dimir Midrange')).toBeUndefined();
    expect((await call('GET', '/api/meta-refresh?format=modern')).json.source).toBe('MTGO');
  });

  it('adds a new archetype with its best recent finish, whose cards we know', async () => {
    rows.push(share(9, 'Domain Zoo', 20, 1.11));
    // The winner holds a card we don't know; the league list is newest but has no place.
    decklists = [list(1, '2026-12-26', 'Winner', 'Domain Zoo', 'Not A Card'), list(2, '2026-12-20', 'Second', 'Domain Zoo', 'Lightning Strike'), list(3, '2026-12-27', 'Leaguer', 'Domain Zoo'), list(4, '2026-12-01', 'Too Old', 'Domain Zoo')];
    standings = [place(1, 1, '9-0-0'), place(2, 2, '7-2-0'), place(3, null, '5-0-0'), place(4, 1, '9-0-0')];
    expect((await refresh()).json.added).toEqual(['Domain Zoo']);
    const zoo = named('Domain Zoo')!;
    expect(zoo).toMatchObject({ kind: 'gauntlet', focus: false, fieldShare: 0.0111 });
    const v = store.all<any>('versions').find((x) => x.deckId === zoo.id);
    expect(v.notes).toBe('MTGO list: 2nd in Modern Challenge 32, 2026-12-20, Second (7-2).');
    expect(v.main).toContainEqual({ name: 'Fire // Ice', qty: 4 });
    expect(v.main).toContainEqual({ name: 'Island', qty: 26 });
  });

  it('does not add a deck we have under another name', async () => {
    rows.push(share(9, 'Jeskai Something', 30, 2));
    decklists = [list(1, '2026-12-26', 'P', 'Jeskai Something')];
    add('Our Name', {}, '4 Fire // Ice\n4 Opt\n4 Monastery Swiftspear\n26 Island\n22 Mountain\n\n4 Negate');
    const r = (await refresh()).json;
    expect(r.added).toEqual([]);
    expect(r.skipped[0]).toMatch(/Our Name/);
  });

  it('writes nothing when neither source can be read', async () => {
    down = true;
    expect((await refresh()).status).toBe(502);
    expect(store.all('metaRefreshes')).toEqual([]);
    expect(named('Boros Energy')!.fieldShare).toBe(0.146);
  });

  describe('a newer list', () => {
    beforeEach(() => {
      decklists = [list(1, '2026-12-22', 'Falcon', 'Dimir Midrange'), list(2, '2026-12-27', 'Other', 'Dimir Midrange', 'Lightning Strike')];
      standings = [place(1, 1, '8-1-0'), place(2, 5, '5-2-0')];
    });
    const newer = (id = 'dimir-frog') => call('GET', `/api/decks/${id}/newer`);
    const take = (id = 1, d = 'dimir-frog') => call('POST', `/api/decks/${d}/newer`, { id });

    it('is offered with its changes and goes on the line nobody changed; the old list stays', async () => {
      const n = (await newer()).json;
      expect(n).toMatchObject({ variant: null, list: { id: 1, player: 'Falcon', rank: 1, record: '8-1', date: '2026-12-22' } });
      expect(n.list.diff).toContainEqual({ name: 'Fire // Ice', before: 0, after: 4, zone: 'main' });
      const v = await take();
      expect(v.status).toBe(201);
      expect(v.json).toMatchObject({ number: 2, parentId: 'dimir-frog-v1' });
      const d = (await call('GET', '/api/decks/dimir-frog')).json;
      expect(d.versions.map((x: any) => [x.number, x.variant ?? null])).toEqual([[1, null], [2, null]]);
      // Not offered again, nor added twice by a second press.
      expect((await newer()).json.list).toBeNull();
      expect((await take()).status).toBe(409);
      expect(store.all<any>('versions').filter((x) => x.deckId === 'dimir-frog')).toHaveLength(2);
    });

    it('goes beside a list someone changed, and beside a focus deck', async () => {
      store.put('versions', { ...store.get<any>('versions', 'dimir-frog-v1'), id: 'mine', number: 2, hash: 'mine', notes: 'More removal', createdBy: 'Ana', createdAt: '2026-12-16T09:00:00Z' });
      expect((await newer()).json.variant).toBe('MTGO 2026-12-22');
      expect((await take()).json).toMatchObject({ number: 3, variant: 'MTGO 2026-12-22' });
      expect((await call('GET', '/api/decks')).json.find((d: any) => d.id === 'dimir-frog').latest.id).toBe('mine');
      decklists.push(list(7, '2026-12-23', 'E', 'Boros Energy'));
      store.put('decks', { ...named('Boros Energy')!, focus: true });
      expect((await newer('boros-energy')).json.variant).toBe('MTGO 2026-12-23');
    });

    it('is not offered for a list under a week old, a team deck, or when MTGO is down', async () => {
      store.put('decks', { ...named('Dimir Frog')!, kind: 'ours' });
      expect((await newer()).json.list).toBeNull();
      store.put('decks', { ...named('Dimir Frog')!, kind: 'gauntlet' });
      store.put('versions', { ...store.get<any>('versions', 'dimir-frog-v1'), createdAt: '2026-12-24T09:00:00Z' });
      expect((await newer()).json.list).toBeNull();
      store.put('versions', { ...store.get<any>('versions', 'dimir-frog-v1'), createdAt: '2026-12-15T09:00:00Z' });
      down = true;
      expect(await newer()).toMatchObject({ status: 200, json: { list: null } });
    });
  });
});
