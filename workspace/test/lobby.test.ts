import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

// The lobby: a host publishes a teammate game from the Play sheet, others see it and join with
// their own deck only. The host's pick holds for the match and for how it is filed.

let app: ReturnType<typeof createApp>;
let store: Store;
type Jar = { cookie: string };
const sam: Jar = { cookie: '' };
const ana: Jar = { cookie: '' };
const bo: Jar = { cookie: '' };
const call = async (jar: Jar | null, method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar?.cookie ? { cookie: jar.cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc && jar) jar.cookie = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const team = { authorization: 'Bearer team-secret' };
const other = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');
const third = izzet.replace('4 Opt', '3 Opt\n1 Negate');
let izzetV: string, otherV: string, thirdV: string, questionId: string;

const host = (jar: Jar, body: Record<string, unknown> = {}) => call(jar, 'POST', '/api/play', { versionId: izzetV, opponent: 'teammate', host: true, match: 'bo3', mode: 'counted', ...body });
const checkIn = (jar: Jar, id: string, status = 'waiting') => call(jar, 'POST', '/api/auth/lobby', { id, status });
const lobby = async (jar: Jar) => (await call(jar, 'GET', '/api/lobby')).json as any[];
const record = (code: string, seats: [string, string][], over: Record<string, unknown> = {}) => ({
  engine: { name: 'phase-rs', version: '0.145.0' }, recordId: `${code}-1-${Math.random().toString(16).slice(2)}`, complete: true, format: 'standard',
  seats: seats.map(([player, deck]) => ({ player, deck })),
  games: [{ number: 1, onPlay: 0, winner: 0 }, { number: 2, onPlay: 1, winner: 0 }],
  ...over,
});

beforeEach(async () => {
  for (const j of [sam, ana, bo]) j.cookie = '';
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret', auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test' } });
  for (const [jar, name] of [[sam, 'Sam'], [ana, 'Ana'], [bo, 'Bo']] as const) {
    expect((await call(jar, 'POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  }
  izzetV = (await call(sam, 'POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet, kind: 'ours' })).json.version.id;
  otherV = (await call(sam, 'POST', '/api/decks', { name: 'Other', format: 'standard', text: other, kind: 'gauntlet' })).json.version.id;
  thirdV = (await call(sam, 'POST', '/api/decks', { name: 'Third', format: 'standard', text: third, kind: 'ours' })).json.version.id;
  questionId = (await call(sam, 'POST', '/api/questions', { title: 'Is Negate good?' })).json.id;
});
afterEach(() => vi.useRealTimers());

describe('lobby', () => {
  it('lists a hosted game once the host is waiting, with the host settings and deck under open lists', async () => {
    const h = await host(sam, { match: 'bo1', assist: 'rehearsal' });
    expect(h.status).toBe(200);
    const url = new URL(h.json.url);
    expect(url.pathname).toBe('/start');
    expect(url.searchParams.get('lobby')).toBe(h.json.game.id);
    expect(url.searchParams.get('code')).toMatch(/^[A-Z0-9]{6}$/);
    expect(url.searchParams.get('match')).toBe('bo1');
    expect(url.searchParams.get('assist')).toBe('rehearsal');
    // Before the host's game page checks in, only the host sees it, as opening.
    expect(await lobby(ana)).toEqual([]);
    expect((await lobby(sam)).map((g) => [g.state, g.mine])).toEqual([['opening', true]]);
    const r = await checkIn(sam, h.json.game.id);
    expect(r.json).toMatchObject({ status: 'open', invite: `https://ws.test/#/join/${h.json.game.id}` });
    const [g] = await lobby(ana);
    expect(g).toMatchObject({ host: 'Sam', mine: false, state: 'waiting', match: 'bo1', assist: 'rehearsal', lists: 'open', mode: 'counted', deck: { name: 'Izzet' } });
    expect(Array.isArray(g.deck.colors)).toBe(true);
  });

  it('hides the host deck from others under closed lists', async () => {
    const h = await host(sam, { lists: 'closed' });
    await checkIn(sam, h.json.game.id);
    expect((await lobby(ana))[0].deck).toBeUndefined();
    expect((await lobby(ana))[0].lists).toBe('closed');
    expect((await lobby(sam))[0].deck.name).toBe('Izzet');
    expect((await call(ana, 'GET', `/api/lobby/${h.json.game.id}`)).json.deck).toBeUndefined();
  });

  it('keeps one open game per player: hosting again closes the last one', async () => {
    const first = await host(sam);
    await checkIn(sam, first.json.game.id);
    const second = await host(sam, { match: 'bo1' });
    expect((await checkIn(sam, first.json.game.id)).json.status).toBe('closed');
    await checkIn(sam, second.json.game.id);
    expect((await lobby(ana)).map((g) => g.id)).toEqual([second.json.game.id]);
    // Only the host checks in or closes.
    expect((await checkIn(ana, second.json.game.id)).status).toBe(403);
    expect((await call(ana, 'DELETE', `/api/lobby/${second.json.game.id}`)).status).toBe(403);
    expect((await call(sam, 'DELETE', `/api/lobby/${second.json.game.id}`)).status).toBe(200);
    expect(await lobby(ana)).toEqual([]);
  });

  it('drops a game whose host page went quiet, and brings it back when it checks in again', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T10:00:00Z'));
    const h = await host(sam);
    await checkIn(sam, h.json.game.id);
    expect(await lobby(ana)).toHaveLength(1);
    vi.setSystemTime(new Date('2026-12-15T10:01:00Z'));
    expect(await lobby(ana)).toEqual([]);
    await checkIn(sam, h.json.game.id);
    expect(await lobby(ana)).toHaveLength(1);
  });

  it('joins with the joiner deck and the host settings; the seat is held for the joiner', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T10:00:00Z'));
    const h = await host(sam, { match: 'bo1', assist: 'rehearsal', mode: 'question', questionId });
    const id = h.json.game.id;
    await checkIn(sam, id);
    // Ana asks for best of three and practice; she gets Sam's game.
    const j = await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id, match: 'bo3', assist: 'practice', mode: 'practice' });
    expect(j.status).toBe(200);
    const url = new URL(j.json.url);
    expect(url.searchParams.get('join')).toBe(h.json.game.id && new URL(h.json.url).searchParams.get('code'));
    expect(url.searchParams.get('lobby')).toBeNull();
    expect(url.searchParams.get('deck')).toBe('Other (gauntlet)');
    expect(url.searchParams.get('match')).toBe('bo1');
    expect(store.all<any>('playIntents').map((i) => [i.player, i.mode, i.questionId, i.assist, i.openGameId])).toEqual([
      ['Sam', 'question', questionId, 'rehearsal', id],
      ['Ana', 'question', questionId, 'rehearsal', id],
    ]);
    // The host learns who took the seat; nobody else can take it or see the game meanwhile.
    expect((await checkIn(sam, id)).json.joiner).toBe('Ana');
    expect((await lobby(sam))[0]).toMatchObject({ state: 'joining', joiner: 'Ana' });
    expect(await lobby(bo)).toEqual([]);
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).json.error).toMatch(/Ana is already joining/);
    expect((await call(sam, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).json.error).toMatch(/your own game/);
    // A claim that never turned into a game lapses.
    vi.setSystemTime(new Date('2026-12-15T10:03:00Z'));
    await checkIn(sam, id);
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).status).toBe(200);
    // Once it started, it is gone from the lobby and can't be joined.
    await checkIn(sam, id, 'started');
    expect(await lobby(sam)).toEqual([]);
    expect((await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id })).json.error).toMatch(/has started/);
  });

  it('a joiner who goes back to another game gives the seat up at once', async () => {
    const h = await host(sam);
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    const joined = await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    const claim = new URL(joined.json.url).searchParams.get('claim');
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).json.error).toMatch(/Ana is already joining/);
    // Only the joiner can give it up.
    await call(bo, 'POST', '/api/auth/lobby/leave', { code, claim });
    expect((await lobby(sam))[0].state).toBe('joining');
    expect((await call(ana, 'POST', '/api/auth/lobby/leave', { code, claim })).status).toBe(200);
    expect((await lobby(sam))[0].state).toBe('waiting');
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).status).toBe(200);
  });

  it('joining closes the joiner own open game', async () => {
    const mine = await host(ana);
    await checkIn(ana, mine.json.game.id);
    const h = await host(sam);
    await checkIn(sam, h.json.game.id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: h.json.game.id });
    expect((await checkIn(ana, mine.json.game.id)).json.status).toBe('closed');
  });

  it('needs a profile to host or join', async () => {
    const legacy = await call(null, 'POST', '/api/play', { versionId: izzetV, opponent: 'teammate', host: true }, team);
    expect(legacy.status).not.toBe(200);
  });

  it('files the match by the host pick, whatever the joiner would have picked', async () => {
    const h = await host(sam, { mode: 'counted' });
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, h.json.game.id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: h.json.game.id, mode: 'practice' });
    // Ana also pressed Play the old way later: her newer pick must not decide it.
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', mode: 'practice' });
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Ana', other], ['Sam', izzet]]), team);
    expect(r.status).toBe(201);
    const s = store.get<any>('sessions', r.json.sessionId);
    expect(s.mode).toBe('counted');
    expect(store.get<any>('openGames', h.json.game.id).status).toBe('started');
  });

  it('lists a started game without a result for both players until it is filed or the game server has given it up', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T10:00:00Z'));
    const inProgress = async (jar: Jar) => (await call(jar, 'GET', '/api/lobby/in-progress')).json as any[];
    const h = await host(sam, { match: 'bo3', mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    expect(await inProgress(sam)).toEqual([]);
    await checkIn(sam, id, 'started');
    expect(await inProgress(sam)).toEqual([{ id, code, opponent: 'Ana', match: 'bo3', mode: 'counted', assist: 'practice', startedAt: '2026-12-15T10:00:00.000Z' }]);
    expect((await inProgress(ana)).map((g) => g.opponent)).toEqual(['Sam']);
    expect(await inProgress(bo)).toEqual([]);
    // A day after a player left, the game server has given the seat up, so it no longer shows.
    vi.setSystemTime(new Date('2026-12-16T12:00:00Z'));
    expect(await inProgress(sam)).toHaveLength(1);
    vi.setSystemTime(new Date('2026-12-17T10:01:00Z'));
    expect(await inProgress(sam)).toEqual([]);
    // Filed: gone too.
    vi.setSystemTime(new Date('2026-12-15T11:00:00Z'));
    expect(await inProgress(ana)).toHaveLength(1);
    expect((await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', other]]), team)).status).toBe(201);
    expect(await inProgress(ana)).toEqual([]);
  });

  it('files an overnight match by the host pick, on the day it began, and stops offering Rejoin', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T22:00:00Z'));
    const h = await host(sam, { match: 'bo3', mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    await checkIn(sam, id, 'started');
    // They left mid-match and finished it the next morning.
    vi.setSystemTime(new Date('2026-12-16T11:00:00Z'));
    expect(await call(sam, 'GET', '/api/lobby/in-progress').then((r) => r.json)).toHaveLength(1);
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', other]]), team);
    expect(store.get<any>('sessions', r.json.sessionId)).toMatchObject({ mode: 'counted', date: '2026-12-15' });
    expect((await call(sam, 'GET', '/api/lobby/in-progress')).json).toEqual([]);
  });

  it('a cancelled lobby game does not decide how another game is filed', async () => {
    const h = await host(sam, { mode: 'counted' });
    await checkIn(sam, h.json.game.id);
    expect((await call(sam, 'DELETE', `/api/lobby/${h.json.game.id}`)).status).toBe(200);
    // Sam plays the same deck against Bo in a game the lobby never listed.
    const r = await call(null, 'POST', '/api/ingest/match', record('QQQ777', [['Sam', izzet], ['Bo', other]]), team);
    expect(r.status).toBe(201);
    expect(store.get<any>('sessions', r.json.sessionId).mode).toBe('exploration');
  });

  it('files and lists the joiner who actually sat down when a lapsed claim was taken by someone else', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T10:00:00Z'));
    const h = await host(sam, { mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    vi.setSystemTime(new Date('2026-12-15T10:02:30Z'));
    await checkIn(sam, id);
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).status).toBe(200);
    // Ana's first connection reached the table first.
    await call(sam, 'POST', '/api/auth/lobby', { id, status: 'started', joiner: 'Ana' });
    const inProgress = async (jar: Jar) => (await call(jar, 'GET', '/api/lobby/in-progress')).json as any[];
    expect((await inProgress(sam)).map((g) => g.opponent)).toEqual(['Ana']);
    expect(await inProgress(ana)).toHaveLength(1);
    expect(await inProgress(bo)).toEqual([]);
    // Ana played the list she claimed with: it counts.
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', other]]), team);
    expect(store.get<any>('sessions', r.json.sessionId).mode).toBe('counted');
  });

  it('a joiner who played a list she never claimed with, or gave up, does not count', async () => {
    const h = await host(sam, { mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    const first = await call(ana, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id });
    await call(ana, 'POST', '/api/auth/lobby/leave', { code, claim: new URL(first.json.url).searchParams.get('claim') });
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    await call(sam, 'POST', '/api/auth/lobby', { id, status: 'started', joiner: 'Ana' });
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', third]]), team);
    expect(store.get<any>('sessions', r.json.sessionId).mode).toBe('exploration');
    expect(store.get<any>('matches', r.json.matchId).tags).toContain('not-the-picked-list');
  });

  it('a late leave from an earlier try does not give up a newer claim', async () => {
    const h = await host(sam, { mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    const first = await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    const second = await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    const claimOf = (r: any) => new URL(r.json.url).searchParams.get('claim');
    expect(claimOf(first)).not.toBe(claimOf(second));
    await call(ana, 'POST', '/api/auth/lobby/leave', { code, claim: claimOf(first) });
    expect(store.get<any>('openGames', id).joiner).toBe('Ana');
    expect((await call(bo, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id })).status).toBe(400);
    await call(ana, 'POST', '/api/auth/lobby/leave', { code, claim: claimOf(second) });
    expect(store.get<any>('openGames', id).joiner).toBeUndefined();
  });

  it('counts a joiner who launched twice with either list they claimed with', async () => {
    const h = await host(sam, { mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    await call(ana, 'POST', '/api/play', { versionId: thirdV, opponent: 'teammate', join: id });
    // The first launch is the one that played.
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', other]]), team);
    expect(store.get<any>('sessions', r.json.sessionId).mode).toBe('counted');
  });

  it('only the first match filed under a lobby code takes its pick, and only one its host played', async () => {
    const h = await host(sam, { mode: 'counted' });
    const id = h.json.game.id;
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: id });
    await checkIn(sam, id, 'started');
    // Someone else's game under the same code doesn't file as Sam's or end his Rejoin.
    const stray = await call(null, 'POST', '/api/ingest/match', record(code, [['Bo', third], ['Ana', other]]), team);
    expect(store.get<any>('sessions', stray.json.sessionId).mode).toBe('exploration');
    expect((await call(sam, 'GET', '/api/lobby/in-progress')).json).toHaveLength(1);
    const first = await call(null, 'POST', '/api/ingest/match', { ...record(code, [['Sam', izzet], ['Ana', other]]), recordId: `${code}-1-aa` }, team);
    expect(store.get<any>('sessions', first.json.sessionId).mode).toBe('counted');
    // A second game in that room (generation 2) is a different match.
    const second = await call(null, 'POST', '/api/ingest/match', { ...record(code, [['Sam', izzet], ['Bo', other]]), recordId: `${code}-2-bb` }, team);
    expect(store.get<any>('sessions', second.json.sessionId).mode).toBe('exploration');
  });

  it('files a lobby match under the host question, and as practice when a seat played another list', async () => {
    const h = await host(sam, { mode: 'question', questionId });
    const code = new URL(h.json.url).searchParams.get('code')!;
    await checkIn(sam, h.json.game.id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: h.json.game.id });
    const r = await call(null, 'POST', '/api/ingest/match', record(code, [['Sam', izzet], ['Ana', other]]), team);
    expect(store.get<any>('sessions', r.json.sessionId)).toMatchObject({ mode: 'controlled', questionId });

    const h2 = await host(sam, { mode: 'counted' });
    const code2 = new URL(h2.json.url).searchParams.get('code')!;
    await checkIn(sam, h2.json.game.id);
    await call(ana, 'POST', '/api/play', { versionId: otherV, opponent: 'teammate', join: h2.json.game.id });
    // Ana switched to the third list in the game client.
    const r2 = await call(null, 'POST', '/api/ingest/match', record(code2, [['Sam', izzet], ['Ana', third]]), team);
    expect(store.get<any>('sessions', r2.json.sessionId).mode).toBe('exploration');
    expect(store.get<any>('matches', r2.json.matchId).tags).toContain('not-the-picked-list');
  });
});
