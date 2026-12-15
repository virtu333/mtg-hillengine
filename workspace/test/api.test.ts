import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
let store: Store;
const call = async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};

beforeEach(() => { store = new Store(':memory:'); app = createApp({ store, cards }); });

async function setup() {
  const ours = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
  const theirs = (await call('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', fieldShare: 0.2, text: izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade') })).json;
  const controlled = (await call('POST', '/api/sessions', { title: 'Test', mode: 'controlled' })).json;
  const explore = (await call('POST', '/api/sessions', { title: 'Explore', mode: 'exploration' })).json;
  return { ours, theirs, controlled, explore };
}

describe('decks', () => {
  it('imports, versions, diffs and exports', async () => {
    const { ours } = await setup();
    expect(ours.version.number).toBe(1);
    expect(ours.version.issues).toEqual([]);
    const same = await call('POST', `/api/decks/${ours.deck.id}/versions`, { text: izzet });
    expect(same.status).toBe(409);
    const v2 = await call('POST', `/api/decks/${ours.deck.id}/versions`, { text: izzet.replace('4 Play with Fire', '2 Play with Fire\n2 Negate') });
    expect(v2.status).toBe(201);
    expect(v2.json.number).toBe(2);
    expect(v2.json.diff).toContainEqual({ name: 'Play with Fire', before: 4, after: 2, zone: 'main' });
    const mtgo = await call('GET', `/api/versions/${v2.json.id}/export?format=mtgo`);
    expect(mtgo.json).toContain('2 Negate');
    const list = (await call('GET', '/api/decks')).json;
    expect(list[0].latest.number).toBe(2);
  });
  it('serves the latest lists as a Phase deck feed', async () => {
    const { ours } = await setup();
    await call('POST', `/api/decks/${ours.deck.id}/versions`, { text: izzet.replace('4 Play with Fire', '2 Play with Fire\n2 Negate') });
    const feed = (await call('GET', '/api/phase/feed')).json;
    expect(feed).toMatchObject({ id: 'team-decks', format: 'standard', version: 1 });
    expect(feed.decks.map((d: any) => d.name).sort()).toEqual(['Golgari (gauntlet)', 'Izzet (team)']);
    const izz = feed.decks.find((d: any) => d.name === 'Izzet (team)');
    expect(izz.description).toBe('v2');
    expect(izz.main).toContainEqual({ count: 2, name: 'Negate' });
    expect(izz.colors).toEqual([]);
    // A second deck of the same name can't be made any more, but older data may hold one.
    expect((await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).status).toBe(409);
    const twin = { ...store.get<any>('decks', ours.deck.id), id: 'twin' };
    store.put('decks', twin);
    store.put('versions', { ...store.get<any>('versions', ours.version.id), id: 'twin-v1', deckId: 'twin' });
    expect((await call('GET', '/api/phase/feed')).json.decks.map((d: any) => d.name)).toContain('Izzet (team) 2');
    expect((await call('GET', '/api/phase/feed?format=__proto__')).status).toBe(400);
    await call('PATCH', `/api/decks/${ours.deck.id}`, { archived: true });
    expect((await call('GET', '/api/phase/feed')).json.decks.map((d: any) => d.name).sort()).toEqual(['Golgari (gauntlet)', 'Izzet (team)']);
    expect((await call('GET', '/api/phase/feed?format=vintage')).status).toBe(400);
  });
  it('previews a paste with unknown cards and legality', async () => {
    const r = (await call('POST', '/api/parse', { text: '4 Opt\n4 Bogus Card\nnonsense' })).json;
    expect(r.unknown).toEqual(['Bogus Card']);
    expect(r.unreadable).toEqual(['nonsense']);
    expect(r.issues.some((i: any) => i.message.includes('at least 60'))).toBe(true);
  });
});

describe('matches and analytics', () => {
  it('counts controlled matches and never exploration', async () => {
    const { ours, theirs, controlled, explore } = await setup();
    const game = (w: 'a' | 'b', aOnPlay: boolean, lossReason?: string) => ({ winner: w, aOnPlay, lossReason });
    await call('POST', '/api/matches', { sessionId: controlled.id, aVersionId: ours.version.id, bVersionId: theirs.version.id, games: [game('a', true), game('b', false, 'flood'), game('a', true)] });
    await call('POST', '/api/matches', { sessionId: controlled.id, aVersionId: theirs.version.id, bVersionId: ours.version.id, games: [game('a', true), game('a', false)] });
    await call('POST', '/api/matches', { sessionId: explore.id, aVersionId: ours.version.id, bVersionId: theirs.version.id, games: [game('a', true), game('a', true)] });
    const m = (await call('GET', '/api/analytics/matrix?modes=controlled')).json;
    expect(m.excludedMatches).toBe(1);
    const cell = m.rows[0].cells[theirs.deck.id];
    expect(cell.matches).toEqual({ w: 1, l: 1, d: 0 });
    expect(cell.games).toEqual({ w: 2, l: 3, d: 0 });
    expect(cell.game1).toEqual({ w: 1, l: 1, d: 0 });
    expect(cell.lossReasons).toEqual({ flood: 1, Untagged: 2 });
    // ours was side B in the second match: B on the play in game 1 since aOnPlay was true -> we were on the draw
    expect(cell.onDraw.l).toBeGreaterThan(0);
    expect(m.rows[0].field).toBeUndefined(); // two matches is too few to count toward the field
    await call('POST', '/api/matches', { sessionId: controlled.id, aVersionId: ours.version.id, bVersionId: theirs.version.id, games: [game('a', true), game('a', false)] });
    const m2 = (await call('GET', '/api/analytics/matrix?modes=controlled')).json;
    expect(m2.rows[0].field.coverage).toBe(0.2);
    expect(m2.rows[0].field.winRate).toBeCloseTo(2 / 3);
  });
  it('rejects a match without a winner', async () => {
    const { ours, theirs, controlled } = await setup();
    const r = await call('POST', '/api/matches', { sessionId: controlled.id, aVersionId: ours.version.id, bVersionId: theirs.version.id, games: [{ aOnPlay: true }] });
    expect(r.status).toBe(400);
  });
});

describe('questions', () => {
  it('orders by score with captain overrides first and requires a reason', async () => {
    await call('POST', '/api/questions', { title: 'Low', pChange: 0.1, cost: 1, hours: 4 });
    const hi = (await call('POST', '/api/questions', { title: 'High', pChange: 0.5, cost: 10, hours: 2 })).json;
    const low = (await call('GET', '/api/questions')).json[1];
    expect(low.title).toBe('Low');
    expect((await call('PATCH', `/api/questions/${low.id}`, { captainRank: 1 })).status).toBe(400);
    await call('PATCH', `/api/questions/${low.id}`, { captainRank: 1, captainReason: 'Two pros on it' });
    const order = (await call('GET', '/api/questions')).json.map((q: any) => q.title);
    expect(order).toEqual(['Low', 'High']);
    expect(hi.number).toBe(2);
  });
});

describe('guides and packets', () => {
  it('freezes only a clean guide and snapshots it into a packet', async () => {
    const { ours } = await setup();
    const g = (await call('POST', '/api/guides', { deckVersionId: ours.version.id })).json;
    expect(g.compiled.ok).toBe(true);
    const bad = await call('PATCH', `/api/guides/${g.id}`, { branches: [...g.branches, { opponent: 'Golgari', side: 'draw', ins: [{ name: 'Negate', qty: 9 }], outs: [] }], frozen: true });
    expect(bad.status).toBe(400);
    const good = (await call('PATCH', `/api/guides/${g.id}`, { branches: [...g.branches, { opponent: 'Golgari', side: 'draw', ins: [{ name: 'Negate', qty: 2 }], outs: [{ name: 'Opt', qty: 2 }] }] })).json;
    expect(good.compiled.ok).toBe(true);
    expect((await call('PATCH', `/api/guides/${g.id}`, { frozen: true })).json.frozen).toBe(true);
    expect((await call('PATCH', `/api/guides/${g.id}`, { branches: [] })).status).toBe(409);

    const p1 = (await call('POST', '/api/packets', { event: 'RC', pilot: 'Sam', deckVersionId: ours.version.id, guideId: g.id })).json;
    expect(p1.release).toBe(1);
    expect(p1.guideSnapshot).toHaveLength(2);
    const p2 = (await call('POST', '/api/packets', { event: 'RC', pilot: 'Sam', deckVersionId: ours.version.id, lineage: p1.lineage, risks: 'Azorius' })).json;
    expect(p2.release).toBe(2);
    expect((await call('GET', `/api/packets/${p1.id}`)).json.superseded).toBe(true);
  });
  it('marks a guide stale when the deck gets a new version', async () => {
    const { ours } = await setup();
    const g = (await call('POST', '/api/guides', { deckVersionId: ours.version.id })).json;
    await call('POST', `/api/decks/${ours.deck.id}/versions`, { text: izzet.replace('4 Opt', '3 Opt\n1 Negate') });
    expect((await call('GET', `/api/guides/${g.id}`)).json.stale).toBe(true);
  });
});

describe('engine ingest', () => {
  it('matches decks by hash, upserts by record id, and defaults to exploration', async () => {
    const { ours, theirs } = await setup();
    const rec = { engine: { name: 'phase-rs', version: '0.1' }, recordId: 'r1', complete: false, seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deckVersionId: theirs.version.id }], games: [{ onPlay: 0, winner: 0 }] };
    const r1 = await call('POST', '/api/ingest/match', rec);
    expect(r1.status).toBe(201);
    expect(r1.json.counts).toBe(false);
    const r2 = await call('POST', '/api/ingest/match', { ...rec, complete: true, games: [{ onPlay: 0, winner: 0 }, { onPlay: 1, winner: 0 }] });
    expect(r2.status).toBe(200);
    expect(r2.json.matchId).toBe(r1.json.matchId);
    const m = (await call('GET', `/api/matches?sessionId=${r1.json.sessionId}`)).json;
    expect(m).toHaveLength(1);
    expect(m[0].aVersionId).toBe(ours.version.id);
    expect(m[0].games).toHaveLength(2);
    expect((await call('GET', '/api/players')).json.map((p: any) => p.name).sort()).toEqual(['Ana', 'Sam']);
  });
  it('counts in a controlled session unless the engine reports manual mode', async () => {
    const { ours, theirs, controlled } = await setup();
    const base = { engine: { name: 'phase-rs', version: '0.1' }, complete: true, sessionId: controlled.id, seats: [{ player: 'Sam', deckVersionId: ours.version.id }, { player: 'Ana', deckVersionId: theirs.version.id }], games: [{ onPlay: 0, winner: 1 }, { onPlay: 0, winner: 1 }] };
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: 'x' })).json.counts).toBe(true);
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: 'y', usedManualMode: true })).json.counts).toBe(false);
  });
  it('a concession between games decides the match, not the game score', async () => {
    const { ours, theirs, controlled } = await setup();
    // Sam wins game 1, then concedes the match while sideboarding.
    const rec = { engine: { name: 'phase-rs', version: '0.1' }, recordId: 'c1', complete: true, sessionId: controlled.id, seats: [{ player: 'Sam', deckVersionId: ours.version.id }, { player: 'Ana', deckVersionId: theirs.version.id }], games: [{ onPlay: 0, winner: 0 }], matchWinner: 1 };
    const r = await call('POST', '/api/ingest/match', rec);
    expect(r.status).toBe(201);
    const m = (await call('GET', `/api/matches?sessionId=${controlled.id}`)).json.find((x: any) => x.id === r.json.matchId);
    expect(m.winner).toBe('b');
    expect(m.games).toHaveLength(1);
    const matrix = (await call('GET', '/api/analytics/matrix')).json;
    const cell = matrix.rows.find((row: any) => row.deck.id === ours.deck.id).cells[theirs.deck.id];
    expect(cell.matches).toEqual({ w: 0, l: 1, d: 0 });
    expect((await call('POST', '/api/ingest/match', { ...rec, recordId: 'c2', matchWinner: 2 })).status).toBe(400);
    // Someone corrects the record: clearing the winner lets the games decide.
    expect((await call('PATCH', `/api/matches/${m.id}`, { winner: 'x' })).status).toBe(400);
    expect((await call('PATCH', `/api/matches/${m.id}`, { winner: null })).json.winner).toBeUndefined();
  });
  it('rejects malformed records with reasons', async () => {
    const r = await call('POST', '/api/ingest/match', { engine: {}, seats: [] });
    expect(r.status).toBe(400);
    expect(r.json.problems.length).toBeGreaterThan(2);
  });
  it('registers an unknown list instead of dropping it', async () => {
    await setup();
    const r = await call('POST', '/api/ingest/match', { engine: { name: 'xmage', version: '1' }, recordId: 'z', complete: true, seats: [{ player: 'A', deck: '60 Island\n' }, { player: 'B', deck: '60 Mountain\n' }], games: [{ onPlay: 0, winner: null }] });
    expect(r.status).toBe(201);
    const decks = (await call('GET', '/api/decks')).json;
    expect(decks.filter((d: any) => d.name.startsWith('Unregistered')).length).toBe(2);
  });
});

describe('auth', () => {
  it('requires the team password when set', async () => {
    app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'secret' });
    expect((await call('GET', '/api/decks')).status).toBe(401);
    expect((await call('GET', '/api/meta')).status).toBe(200);
    const ok = await app.request('/api/decks', { headers: { authorization: 'Bearer secret' } });
    expect(ok.status).toBe(200);
    const basic = (cred: string) => app.request('/api/phase/feed', { headers: { authorization: `Basic ${Buffer.from(cred).toString('base64')}` } });
    expect((await basic('team:secret')).status).toBe(200);
    expect((await basic('team:wrong')).status).toBe(401);
    expect((await basic('secret:')).status).toBe(401);
  });
});
