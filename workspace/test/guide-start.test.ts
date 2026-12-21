import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

afterEach(() => { vi.useRealTimers(); });

const call = (app: ReturnType<typeof createApp>) => async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() as any };
};

describe('starting a sideboard guide', () => {
  it('shows teammates nothing until something is written, and starting twice gives the same guide', async () => {
    const api = call(createApp({ store: new Store(':memory:'), cards }));
    const d = (await api('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const g = (await api('POST', '/api/guides', { deckVersionId: d.version.id })).json;
    expect(g.branches).toHaveLength(1);

    // Started and left: not on the deck, not in the guide list.
    expect((await api('GET', `/api/decks/${d.deck.id}`)).json.guides).toEqual([]);
    expect((await api('GET', '/api/guides')).json).toEqual([]);
    // Starting again opens the same empty guide.
    expect((await api('POST', '/api/guides', { deckVersionId: d.version.id })).json.id).toBe(g.id);
    // The person who started it can still open it.
    expect((await api('GET', `/api/guides/${g.id}`)).status).toBe(200);

    // A note makes it a guide everyone sees.
    const unknown = g.branches[0];
    expect((await api('PATCH', `/api/guides/${g.id}`, { branch: { ...unknown, note: 'Keep cheap spells' }, base: unknown })).status).toBe(200);
    expect((await api('GET', `/api/decks/${d.deck.id}`)).json.guides.map((x: any) => x.id)).toEqual([g.id]);
    expect((await api('GET', '/api/guides')).json.map((x: any) => x.id)).toEqual([g.id]);

    // So does adding a matchup, even before its swaps.
    const d2 = (await api('POST', '/api/decks', { name: 'Izzet Two', text: izzet })).json;
    const g2 = (await api('POST', '/api/guides', { deckVersionId: d2.version.id })).json;
    expect((await api('PATCH', `/api/guides/${g2.id}`, { branch: { id: 'ramp', opponent: 'Ramp', side: 'either', ins: [], outs: [] }, base: null })).status).toBe(200);
    expect((await api('GET', `/api/decks/${d2.deck.id}`)).json.guides.map((x: any) => x.id)).toEqual([g2.id]);
  });
});

describe('a guide emptied later', () => {
  it('stays listed, so its history can bring it back', async () => {
    // Started and changed within one millisecond, as a script or a fast machine can.
    vi.useFakeTimers({ toFake: ['Date'], now: Date.parse('2026-12-21T20:30:00Z') });
    const api = call(createApp({ store: new Store(':memory:'), cards }));
    const d = (await api('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const g = (await api('POST', '/api/guides', { deckVersionId: d.version.id })).json;
    const unknown = g.branches[0];
    const noted = { ...unknown, note: 'Keep cheap spells' };
    await api('PATCH', `/api/guides/${g.id}`, { branch: noted, base: unknown });
    // The note is taken out again: nothing written, but it was written once.
    await api('PATCH', `/api/guides/${g.id}`, { branch: unknown, base: noted });
    expect((await api('GET', `/api/decks/${d.deck.id}`)).json.guides.map((x: any) => x.id)).toEqual([g.id]);
    // Starting a guide doesn't add a second one next to it.
    expect((await api('GET', '/api/guides')).json.map((x: any) => x.id)).toEqual([g.id]);
  });

  it('stays listed while frozen, so it can be unfrozen', async () => {
    const api = call(createApp({ store: new Store(':memory:'), cards }));
    const d = (await api('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const g = (await api('POST', '/api/guides', { deckVersionId: d.version.id })).json;
    expect((await api('PATCH', `/api/guides/${g.id}`, { frozen: true })).status).toBe(200);
    expect((await api('GET', `/api/decks/${d.deck.id}`)).json.guides.map((x: any) => x.id)).toEqual([g.id]);
  });
});
