import { mkdtempSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync, gzipSync } from 'node:zlib';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import type { Match, Session } from '../shared/model.ts';
import { cards, izzet } from './fixtures.ts';

type App = ReturnType<typeof createApp>;
const TEAM = 'team-secret';
const RECORD = 'ABCD-1-ff';

function browser(app: App, host = 'ws.test') {
  const jar = new Map<string, string>();
  const req = async (method: string, p: string, body?: unknown, headers: Record<string, string> = {}) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://${host}${p}`, {
      method,
      headers: { host, 'content-type': 'application/json', ...(cookie ? { cookie } : {}), ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (/max-age=0/i.test(sc) || v === '') jar.delete(k); else jar.set(k, v);
    }
    const bytes = Buffer.from(await res.arrayBuffer());
    const text = (res.headers.get('content-encoding') === 'gzip' ? gunzipSync(bytes) : bytes).toString();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json, headers: res.headers, location: res.headers.get('location') ?? '' };
  };
  return { req };
}

let app: App;
let store: Store;
let calls: string[];
let dir: string;

const okPhase = (async (url: string) => {
  calls.push(url);
  const seat = Number(new URL(url).searchParams.get('seat'));
  const hands = new URL(url).searchParams.get('hands');
  return Response.json({ v: 1, build: 'abc', seat, hands, steps: [{ kind: 'start', game: 1, turn: 0, label: 'Game 1 begins', quiet: false, verified: true, takenBack: false, life: [20, 20] }], frames: [{ turn_number: 0 }] });
}) as unknown as typeof fetch;

/** A workspace with one finished Phase match between Sam and Ana, not yet recorded. */
function build(phaseFetch: typeof fetch) {
  dir = mkdtempSync(path.join(tmpdir(), 'replays-'));
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: TEAM, auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test' }, decisionsDir: dir, phase: { url: 'http://phase.internal:9374', token: TEAM, fetch: phaseFetch } });
  const session: Session = { id: 's1', title: 'Team games', date: '2026-12-15', mode: 'counted', notes: '', createdAt: '2026-12-15T00:00:00Z' };
  store.put('sessions', session);
  const match: Match = {
    id: 'm1', sessionId: 's1', aVersionId: 'v-a', bVersionId: 'v-b', aPlayer: 'Sam', bPlayer: 'Ana',
    games: [{ number: 1, aOnPlay: true, winner: 'a' }], complete: true, source: 'engine',
    engine: { name: 'phase-rs', version: 'abc', recordId: RECORD },
  } as Match;
  store.put('matches', match);
}

beforeEach(() => {
  calls = [];
  build(okPhase);
});

async function signup(name: string) {
  const b = browser(app);
  const r = await b.req('POST', '/api/auth/signup', { name, password: 'long enough', invite: TEAM });
  expect(r.status).toBe(201);
  return b;
}

const upload = () => app.request('http://ws.test/api/ingest/decisions?recordId=' + RECORD, {
  method: 'POST', headers: { host: 'ws.test', authorization: `Bearer ${TEAM}`, 'content-type': 'application/gzip' },
  body: new Uint8Array(gzipSync('{"t":"start"}\n')),
});

describe('replays', () => {
  it('lets the team watch a recorded match, computes each view once, and links it from the match page', async () => {
    const dave = await signup('Dave'); // first profile: admin
    const sam = await signup('Sam');
    const kim = await signup('Kim');

    // No recording yet: no Watch link, and the replay is not found.
    expect((await kim.req('GET', '/api/sessions/s1')).json.matches[0].replayUrl).toBeUndefined();
    expect((await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=0`)).status).toBe(404);
    expect(calls).toHaveLength(0);

    expect((await upload()).status).toBe(201);
    const row = (await kim.req('GET', '/api/sessions/s1')).json.matches[0];
    expect(row.replayUrl).toBe(`https://game.test/replay/team/${RECORD}`);
    expect(row.canSetReplayAccess).toBe(false);
    expect((await sam.req('GET', '/api/sessions/s1')).json.matches[0].canSetReplayAccess).toBe(true);

    const both = await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=both`, undefined, { 'accept-encoding': 'gzip' });
    expect(both.status).toBe(200);
    expect(both.headers.get('content-encoding')).toBe('gzip');
    expect(both.json.meta).toMatchObject({ recordId: RECORD, matchId: 'm1', players: ['Sam', 'Ana'], view: 'both', access: 'team', games: [{ number: 1, winner: 'a' }] });
    expect(both.json.replay).toMatchObject({ seat: 0, hands: 'both', steps: [{ label: 'Game 1 begins' }] });
    expect(calls).toEqual(['http://phase.internal:9374/review/replay?seat=0&hands=both']);

    // The same view again is served from the cache; another view is computed once.
    await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=both`);
    const ana = await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=1`);
    expect(ana.json.replay).toMatchObject({ seat: 1, hands: 'seat' });
    await sam.req('GET', `/api/auth/replay?record=${RECORD}&view=1`);
    expect(calls).toEqual(['http://phase.internal:9374/review/replay?seat=0&hands=both', 'http://phase.internal:9374/review/replay?seat=1&hands=seat']);

    // A log sent again with more in it is replayed again.
    const more = await app.request('http://ws.test/api/ingest/decisions?recordId=' + RECORD, {
      method: 'POST', headers: { host: 'ws.test', authorization: `Bearer ${TEAM}`, 'content-type': 'application/gzip' },
      body: new Uint8Array(gzipSync('{"t":"start"}\n{"t":"end"}\n')),
    });
    expect(more.status).toBeLessThan(300);
    await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=1`);
    expect(calls).toHaveLength(3);

    // Signed out: nothing. Bad input: refused.
    expect((await browser(app).req('GET', `/api/auth/replay?record=${RECORD}&view=0`)).status).toBe(401);
    expect((await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=2`)).status).toBe(400);
    expect((await kim.req('GET', '/api/auth/replay?record=../x&view=0')).status).toBe(400);

    // An admin deleting the recording takes the replay and its Watch link with it.
    expect((await dave.req('DELETE', `/api/admin/decisions/${RECORD}`)).status).toBe(200);
    expect((await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=1`)).status).toBe(404);
    expect((await kim.req('GET', '/api/sessions/s1')).json.matches[0].replayUrl).toBeUndefined();
    expect(readdirSync(path.join(dir, 'replays'))).toEqual([]);
  });

  it('keeps the replay to the two players when a player says so', async () => {
    const dave = await signup('Dave'); // admin
    const sam = await signup('Sam');
    const ana = await signup('Ana');
    const kim = await signup('Kim');
    expect((await upload()).status).toBe(201);

    // Only the two players and admins choose.
    expect((await kim.req('PUT', '/api/matches/m1/replay-access', { access: 'players' })).status).toBe(403);
    expect((await sam.req('PUT', '/api/matches/m1/replay-access', { access: 'nobody' })).status).toBe(400);
    expect((await sam.req('PUT', '/api/matches/m1/replay-access', { access: 'players' })).json).toEqual({ access: 'players' });

    // A teammate can't open any view, and the match page shows them no Watch link.
    for (const view of ['both', '0', '1']) expect((await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=${view}`)).status).toBe(403);
    expect(calls).toHaveLength(0);
    expect((await kim.req('GET', '/api/sessions/s1')).json.matches[0].replayUrl).toBeUndefined();
    // Both players and admins still watch, in any view.
    for (const who of [sam, ana, dave]) {
      const r = await who.req('GET', `/api/auth/replay?record=${RECORD}&view=both`);
      expect(r.status).toBe(200);
      expect(r.json.meta.access).toBe('players');
      expect((await who.req('GET', '/api/sessions/s1')).json.matches[0].replayUrl).toBeDefined();
    }

    // Either player can open it back up.
    expect((await ana.req('PUT', '/api/matches/m1/replay-access', { access: 'team' })).status).toBe(200);
    expect((await kim.req('GET', `/api/auth/replay?record=${RECORD}&view=1`)).status).toBe(200);
  });

  it('lets a game-site session watch, and reports a game server failure without caching it', async () => {
    let fail = true;
    build((async (url: string) => {
      calls.push(url);
      return fail ? Response.json({ error: 'Replay failed' }, { status: 422 }) : Response.json({ v: 1, steps: [], frames: [] });
    }) as unknown as typeof fetch);
    await signup('Dave');
    expect((await upload()).status).toBe(201);
    // Sign in on the workspace, then hand the sign-in to the game site, as nginx does there.
    const ws = browser(app, 'ws.test');
    expect((await ws.req('POST', '/api/auth/login', { name: 'Dave', password: 'long enough' })).status).toBe(200);
    const b = browser(app, 'game.test');
    const start = await b.req('GET', '/api/auth/sso/start', undefined, { 'x-original-uri': `/replay/team/${RECORD}` });
    const toWs = new URL(start.location);
    const hop = new URL((await ws.req('GET', toWs.pathname + toWs.search)).location);
    expect((await b.req('GET', hop.pathname + hop.search)).location).toBe(`/replay/team/${RECORD}`);
    expect((await b.req('GET', '/api/decks')).status).toBe(401); // a game-site session
    const bad = await b.req('GET', `/api/auth/replay?record=${RECORD}&view=0`);
    expect(bad.status).toBe(502);
    expect(bad.json.error).toContain('Replay failed');
    fail = false;
    expect((await b.req('GET', `/api/auth/replay?record=${RECORD}&view=0`)).status).toBe(200);
  });

  it('keeps the players-only setting when the game server sends the match again, and never shows an unfinished match', async () => {
    const ingest = (body: unknown) => app.request('http://ws.test/api/ingest/match', {
      method: 'POST', headers: { host: 'ws.test', authorization: `Bearer ${TEAM}`, 'content-type': 'application/json' }, body: JSON.stringify(body),
    });
    const record = (recordId: string, complete: boolean) => ({ engine: { name: 'phase-rs', version: '1' }, recordId, complete, seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 1 }] });
    await signup('Dave');
    const sam = await signup('Sam');
    const kim = await signup('Kim');
    const send = (recordId: string) => app.request('http://ws.test/api/ingest/decisions?recordId=' + recordId, {
      method: 'POST', headers: { host: 'ws.test', authorization: `Bearer ${TEAM}`, 'content-type': 'application/gzip' }, body: new Uint8Array(gzipSync('{"t":"start"}\n')),
    });

    expect((await ingest(record('FILED-1-aa', true))).status).toBeLessThan(300);
    expect((await send('FILED-1-aa')).status).toBe(201);
    const filed = store.all<Match>('matches').find((m) => m.engine?.recordId === 'FILED-1-aa')!;
    expect((await sam.req('PUT', `/api/matches/${filed.id}/replay-access`, { access: 'players' })).status).toBe(200);
    // The outbox sends the same record again after a lost answer.
    expect((await ingest(record('FILED-1-aa', true))).status).toBeLessThan(300);
    expect(store.get<Match>('matches', filed.id)?.replayAccess).toBe('players');
    expect((await kim.req('GET', '/api/auth/replay?record=FILED-1-aa&view=0')).status).toBe(403);

    // A match still being played has no replay, even with a log.
    expect((await ingest(record('LIVE-1-bb', false))).status).toBeLessThan(300);
    expect((await send('LIVE-1-bb')).status).toBe(201);
    expect((await kim.req('GET', '/api/auth/replay?record=LIVE-1-bb&view=0')).status).toBe(404);
    expect(calls.filter((u) => u.includes('replay'))).toHaveLength(0);
  });
});
