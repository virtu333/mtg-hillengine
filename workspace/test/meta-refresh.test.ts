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
