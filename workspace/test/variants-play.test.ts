import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
let cookie = '';
const call = async (method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc) cookie = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const team = { authorization: 'Bearer team-secret' };
const negate = izzet.replace('4 Play with Fire', '2 Play with Fire\n2 Negate');

beforeEach(async () => {
  cookie = '';
  app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret', auth: { gameUrl: 'https://game.test' } });
  expect((await call('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
});

const newDeck = async () => (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;

describe('variants', () => {
  it('branches a named variant off a version, numbers it per deck, and keeps main separate', async () => {
    const d = await newDeck();
    const v2 = (await call('POST', `/api/decks/${d.deck.id}/versions`, { text: izzet.replace('4 Opt', '3 Opt\n1 Negate') })).json;
    const nv = await call('POST', `/api/decks/${d.deck.id}/versions`, { text: negate, variant: 'Negate', parentId: d.version.id, newVariant: true });
    expect(nv.status).toBe(201);
    expect(nv.json).toMatchObject({ number: 3, variant: 'Negate', parentId: d.version.id });
    expect(nv.json.diff).toContainEqual({ name: 'Negate', before: 0, after: 2, zone: 'main' });
    // Same name again is refused; "Main" is reserved.
    expect((await call('POST', `/api/decks/${d.deck.id}/versions`, { text: izzet, variant: 'Negate', newVariant: true })).status).toBe(400);
    expect((await call('POST', `/api/decks/${d.deck.id}/versions`, { text: izzet, variant: 'main' })).status).toBe(400);
    // Editing the variant continues its line; editing main continues main.
    const nv2 = (await call('POST', `/api/decks/${d.deck.id}/versions`, { text: negate.replace('4 Opt', '3 Opt\n1 Abrade'), variant: 'Negate' })).json;
    expect(nv2).toMatchObject({ number: 4, variant: 'Negate', parentId: nv.json.id });
    const list = (await call('GET', '/api/decks')).json;
    expect(list[0].latest.id).toBe(v2.id);
    expect(list[0].variants).toEqual([{ id: nv2.id, number: 4, name: 'Negate' }]);
    // The game client gets main and each variant's newest list.
    const feed = (await call('GET', '/api/phase/feed')).json;
    expect(feed.decks.map((x: any) => [x.name, x.description])).toEqual([['Izzet (team)', 'v2'], ['Izzet · Negate (team)', 'v4']]);
  });

  it('makes a variant main and carries the guide forward', async () => {
    const d = await newDeck();
    const g = (await call('POST', '/api/guides', { deckVersionId: d.version.id })).json;
    await call('PATCH', `/api/guides/${g.id}`, { branches: [{ id: 'u', opponent: 'unknown', side: 'either', ins: [{ name: 'Negate', qty: 2 }], outs: [{ name: 'Play with Fire', qty: 2 }] }] });
    const nv = (await call('POST', `/api/decks/${d.deck.id}/versions`, { text: negate, variant: 'Negate', parentId: d.version.id, newVariant: true })).json;
    const detail = (await call('GET', `/api/decks/${d.deck.id}`)).json;
    const copied = detail.guides.find((x: any) => x.deckVersionId === nv.id);
    expect(copied).toBeTruthy();
    const view = (await call('GET', `/api/guides/${copied.id}`)).json;
    expect(view.branches[0].ins).toEqual([{ name: 'Negate', qty: 2 }]);
    expect(view.frozen).toBe(false);
    const main = await call('POST', `/api/versions/${nv.id}/make-main`);
    expect(main.status).toBe(201);
    expect(main.json).toMatchObject({ number: 3, parentId: nv.id, notes: 'From Negate v2.' });
    expect(main.json.variant).toBeUndefined();
    expect((await call('GET', '/api/decks')).json[0].latest.id).toBe(main.json.id);
    expect((await call('POST', `/api/versions/${main.json.id}/make-main`)).status).toBe(400);
    // The adopted variant no longer shows as its own build: main carries its list.
    expect((await call('GET', '/api/decks')).json[0].variants).toEqual([]);
    expect((await call('GET', '/api/phase/feed')).json.decks.map((x: any) => x.name)).toEqual(['Izzet (team)']);
    // A game with that list now belongs to the new main version.
    const r = (await call('POST', '/api/ingest/match', { engine: { name: 'phase-rs', version: '1' }, recordId: 'mm', complete: true, seats: [{ player: 'Sam', deck: negate }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 0 }] }, team)).json;
    expect((await call('GET', '/api/matches')).json.find((m: any) => m.id === r.matchId).aVersionId).toBe(main.json.id);
  });

  it('gives each deck its colors from nonland cards', async () => {
    const d = await newDeck();
    const s = (await call('GET', '/api/decks')).json.find((x: any) => x.id === d.deck.id);
    expect(Array.isArray(s.colors)).toBe(true);
  });
});

describe('Play sheet', () => {
  const rec = (id: string, seat0: object, started = new Date().toISOString()) => ({ engine: { name: 'phase-rs', version: '1' }, recordId: id, startedAt: started, complete: true, seats: [{ player: 'Sam', ...seat0 }, { player: 'Ana', deck: izzet.replace('4 Opt', '4 Abrade') }], games: [{ onPlay: 0, winner: 0 }, { onPlay: 1, winner: 0 }] });

  it('files a Counted game into the day\'s team games session', async () => {
    const d = await newDeck();
    const p = await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted' });
    expect(p.json).toMatchObject({ url: `https://game.test/start?deck=Izzet+%28team%29&format=Standard&version=${d.version.id}&vs=teammate&match=bo3`, recorded: true });
    const r = (await call('POST', '/api/ingest/match', rec('m1', { deck: izzet }), team)).json;
    expect(r.counts).toBe(true);
    const s = (await call('GET', `/api/sessions/${r.sessionId}`)).json;
    expect(s.session ?? s).toMatchObject({ title: 'Team games', mode: 'counted' });
  });

  it('files a question game into that question\'s session', async () => {
    const d = await newDeck();
    const q = (await call('POST', '/api/questions', { title: 'Negate main?', decision: 'Main or side' })).json;
    await call('POST', '/api/play', { versionId: d.version.id, mode: 'question', questionId: q.id });
    const r = (await call('POST', '/api/ingest/match', rec('m2', { deck: izzet }), team)).json;
    const s = (await call('GET', `/api/sessions/${r.sessionId}`)).json;
    expect(s.session ?? s).toMatchObject({ mode: 'controlled', questionId: q.id });
    expect((await call('GET', '/api/questions')).json[0].matchCount).toBe(1);
  });

  it('keeps it as practice when the list played is not the one picked, or when practice was picked', async () => {
    const d = await newDeck();
    await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted' });
    const r = (await call('POST', '/api/ingest/match', rec('m3', { deck: negate }), team)).json;
    expect(r.counts).toBe(false);
    expect((await call('GET', '/api/matches')).json.find((m: any) => m.id === r.matchId).tags).toContain('not-the-picked-list');
    await call('POST', '/api/play', { versionId: d.version.id, mode: 'practice' });
    expect((await call('POST', '/api/ingest/match', rec('m4', { deck: izzet }), team)).json.counts).toBe(false);
  });

  it('sends the bot deck the player picked, and refuses one the client does not offer', async () => {
    const d = await newDeck();
    const p = await call('POST', '/api/play', { versionId: d.version.id, opponent: 'bot', match: 'bo1', botVersionId: d.version.id });
    expect(new URL(p.json.url).searchParams.get('bot')).toBe('Izzet (team)');
    expect(p.json.botDeckName).toBe('Izzet (team)');
    const random = await call('POST', '/api/play', { versionId: d.version.id, opponent: 'bot', match: 'bo1' });
    expect(new URL(random.json.url).searchParams.get('bot')).toBeNull();
    const mate = await call('POST', '/api/play', { versionId: d.version.id, mode: 'practice', botVersionId: d.version.id });
    expect(new URL(mate.json.url).searchParams.get('bot')).toBeNull();
    expect((await call('POST', '/api/play', { versionId: d.version.id, opponent: 'bot', botVersionId: 'nope' })).status).toBe(400);
  });

  it('ignores picks older than 12 hours and refuses lists the client does not offer', async () => {
    const d = await newDeck();
    await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted' });
    const later = new Date(Date.now() + 13 * 3600_000).toISOString();
    expect((await call('POST', '/api/ingest/match', rec('m5', { deck: izzet }, later), team)).json.counts).toBe(false);
    await call('POST', `/api/decks/${d.deck.id}/versions`, { text: negate });
    expect((await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted' })).status).toBe(400);
  });
});

describe('review fixes', () => {
  it('answers 404, not a server error, when a body leaves out the id', async () => {
    expect((await call('POST', '/api/play', {})).status).toBe(404);
    expect((await call('POST', '/api/packets', { event: 'RC', pilot: 'Sam' })).status).toBe(404);
  });

  it('names the variant in a session\'s match rows', async () => {
    const d = await newDeck();
    const nv = (await call('POST', `/api/decks/${d.deck.id}/versions`, { text: negate, variant: 'Negate', parentId: d.version.id, newVariant: true })).json;
    const s = (await call('POST', '/api/sessions', { mode: 'counted' })).json;
    expect((await call('POST', '/api/matches', { sessionId: s.id, aVersionId: nv.id, bDeck: 'Mono-Red', games: [{ aOnPlay: true, winner: 'a' }, { aOnPlay: false, winner: 'a' }] })).status).toBe(201);
    const view = (await call('GET', `/api/sessions/${s.id}`)).json;
    expect(view.matches[0].aDeckName).toBe('Izzet · Negate v2');
  });
});
