import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { isFocus } from '../shared/model.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
const call = async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() as any };
};
beforeEach(() => { app = createApp({ store: new Store(':memory:'), cards }); });

describe('focus decks', () => {
  it('follow the old kind until pinned or unpinned', () => {
    expect(isFocus({ kind: 'ours' })).toBe(true);
    expect(isFocus({ kind: 'gauntlet' })).toBe(false);
    expect(isFocus({ kind: 'gauntlet', focus: true })).toBe(true);
    expect(isFocus({ kind: 'ours', focus: false })).toBe(false);
  });

  it('a pin changes the matchup rows but not the game client name', async () => {
    const meta = (await call('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', fieldShare: 0.2, text: izzet })).json;
    const ours = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet.replace('4 Play with Fire', '4 Negate') })).json;
    const s = (await call('POST', '/api/sessions', { title: 'T', mode: 'counted' })).json;
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: ours.version.id, bVersionId: meta.version.id, games: [{ winner: 'a', aOnPlay: true }, { winner: 'a', aOnPlay: false }] });
    const rows = async () => (await call('GET', '/api/analytics/matrix?modes=counted&format=standard')).json.rows.map((r: any) => r.deck.name).sort();
    expect(await rows()).toEqual(['Izzet']);

    expect((await call('PATCH', `/api/decks/${meta.deck.id}`, { focus: true })).json.focus).toBe(true);
    await call('PATCH', `/api/decks/${ours.deck.id}`, { focus: false });
    expect(await rows()).toEqual(['Golgari']);

    const feed = (await call('GET', '/api/phase/feed')).json.decks.map((d: any) => d.name).sort();
    expect(feed).toEqual(['Golgari (gauntlet)', 'Izzet (team)']);
    const versions = (await call('GET', '/api/versions')).json;
    expect(versions.find((v: any) => v.deckName === 'Golgari').focus).toBe(true);
  });

  it('a new import can start unpinned', async () => {
    const d = (await call('POST', '/api/decks', { name: 'Brew', focus: false, text: izzet })).json;
    expect(isFocus(d.deck)).toBe(false);
  });
});

describe('pin history and no pins', () => {
  it('records each change after a baseline, and with nothing pinned every deck that played gets a row', async () => {
    const meta = (await call('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', fieldShare: 0.2, text: izzet })).json;
    const ours = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet.replace('4 Play with Fire', '4 Negate') })).json;
    const s = (await call('POST', '/api/sessions', { title: 'T', mode: 'counted' })).json;
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: ours.version.id, bVersionId: meta.version.id, games: [{ winner: 'a', aOnPlay: true }, { winner: 'a', aOnPlay: false }] });
    await call('PATCH', `/api/decks/${ours.deck.id}`, { focus: false });
    await call('PATCH', `/api/decks/${ours.deck.id}`, { focus: false }); // no change, no entry
    const pins = (await call('GET', '/api/pins?format=standard')).json;
    expect(pins.map((p: any) => [p.deckId, p.focus, !!p.baseline])).toEqual([[ours.deck.id, true, true], [ours.deck.id, false, false]]);
    const rows = (await call('GET', '/api/analytics/matrix?modes=counted&format=standard')).json.rows.map((r: any) => r.deck.name).sort();
    expect(rows).toEqual(['Golgari', 'Izzet']);
  });
});
