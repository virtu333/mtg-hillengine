import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards } from './fixtures.ts';

type App = ReturnType<typeof createApp>;

function browser(app: App, host = 'ws.test') {
  const jar = new Map<string, string>();
  const req = async (method: string, p: string, body?: unknown) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://${host}${p}`, {
      method,
      headers: { host, 'content-type': 'application/json', ...(cookie ? { cookie } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (/max-age=0/i.test(sc) || v === '') jar.delete(k); else jar.set(k, v);
    }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
  return { req };
}

const prompt = {
  v: 1,
  board: {
    game: 2, turn: 4, phase: 'DeclareBlockers', your_turn: false, decision: 'DeclareBlockers',
    you: { life: 14, library: 40, hand_count: 2, hand: [{ r: 'o1', name: 'Shock' }, { r: 'o2', name: 'Mountain' }], graveyard: [], exile: [], battlefield: [{ r: 'o3', name: 'Mountain', types: ['land'] }] },
    opponent: { life: 17, library: 39, hand_count: 4, hand: [], graveyard: [], exile: [], battlefield: [{ r: 'o4', name: 'Spyglass Siren', types: ['creature'], power: 1, toughness: 1, attacking: true }] },
    stack: [],
  },
  history: [{ turn: 4, phase: 'DeclareAttackers', text: 'Opponent attacks with Spyglass Siren' }],
};
const reveal = {
  played: [{ turn: 4, phase: 'DeclareBlockers', text: 'You declare no blockers' }],
  continuation: [{ turn: 4, phase: 'CombatDamage', text: 'Spyglass Siren deals 1 damage to you' }],
  game_result: 'lost',
};

let app: App;
let calls: { url: string; auth: string | null; bytes: number }[];
const TEAM = 'team-secret';

beforeEach(() => {
  const dir = mkdtempSync(path.join(tmpdir(), 'reviews-'));
  calls = [];
  const fakePhase = (async (url: string, init: RequestInit) => {
    calls.push({ url, auth: new Headers(init.headers).get('authorization'), bytes: (init.body as Uint8Array).length });
    if (url.includes('/review/index')) {
      return Response.json({ build: 'abc', decisions: [{ ordinal: 0, line: 3, actor: 1, game: 2, turn: 4, phase: 'DeclareBlockers', prompt: 'DeclareBlockers', label: 'Pass', verified: true }] });
    }
    if (url.includes('ordinal=9')) return Response.json({ error: 'Position unavailable', reason: 'Replay could not reach this decision.' }, { status: 422 });
    return Response.json({ ordinal: 0, line: 3, seat: 1, prompt: { ...prompt, extra: 'not allowed' }, reveal });
  }) as unknown as typeof fetch;
  app = createApp({ store: new Store(':memory:'), cards, teamPassword: TEAM, auth: { adminToken: 'admin-token' }, decisionsDir: dir, phase: { url: 'http://phase.internal:9374', token: TEAM, fetch: fakePhase } });
});

const legacy = (method: string, p: string, body?: Uint8Array<ArrayBuffer> | Record<string, unknown>) =>
  app.request(p, { method, headers: { authorization: `Bearer ${TEAM}`, 'content-type': body instanceof Uint8Array ? 'application/gzip' : 'application/json' }, body: body instanceof Uint8Array ? body : body === undefined ? undefined : JSON.stringify(body) });

async function signup(name: string) {
  const b = browser(app);
  const r = await b.req('POST', '/api/auth/signup', { name, password: 'long enough', invite: TEAM });
  expect(r.status).toBe(201);
  return b;
}

describe('blind review', () => {
  it('serves the seat view, holds the play until an answer, and keeps the first answer', async () => {
    const captain = await signup('Dave'); // first profile: admin
    const sam = await signup('Sam');
    const ana = await signup('Ana');
    expect((await legacy('POST', '/api/ingest/decisions?recordId=ABCD-1-ff', new Uint8Array(gzipSync('{"t":"start"}\n')))).status).toBe(201);

    // A member picks a decision from the log.
    const logs = await sam.req('GET', '/api/review/logs');
    expect(logs.json.map((l: any) => l.recordId)).toEqual(['ABCD-1-ff']);
    const index = await sam.req('GET', '/api/review/logs/ABCD-1-ff');
    expect(index.json.decisions[0]).toMatchObject({ ordinal: 0, line: 3 });
    expect(calls[0]).toMatchObject({ url: 'http://phase.internal:9374/review/index', auth: `Bearer ${TEAM}` });
    const made = await sam.req('POST', '/api/reviews', { recordId: 'ABCD-1-ff', ordinal: 0, line: 3 });
    expect(made.status).toBe(201);
    expect(calls[1].url).toBe('http://phase.internal:9374/review/position?ordinal=0&line=3');
    const id = made.json.id;
    expect(made.json.title).toBe('Game 2 · Turn 4 · Declare blockers');
    expect(made.json.reveal.played).toHaveLength(1); // the curator already knows

    // The reviewer sees the position and nothing that points at the answer or the match.
    const blind = await ana.req('GET', `/api/reviews/${id}`);
    expect(blind.status).toBe(200);
    expect(blind.json.prompt).toEqual(prompt);
    for (const k of ['reveal', 'answers', 'source', 'resolution']) expect(blind.json[k]).toBeUndefined();
    const raw = JSON.stringify(blind.json);
    for (const leak of ['ABCD-1-ff', 'recordId', 'declare no blockers', 'lost', 'not allowed', 'logDigest', 'ordinal']) expect(raw).not.toContain(leak);
    expect(blind.json.cards['Spyglass Siren'] ?? null).toBeDefined();
    expect((await ana.req('GET', '/api/reviews')).json[0]).toMatchObject({ id, answered: false, forMe: true, picked: false });

    // The rest stays hidden until the play is shown.
    expect((await ana.req('POST', `/api/reviews/${id}/rest`)).status).toBe(403);
    expect((await ana.req('POST', `/api/reviews/${id}/answer`, { line: 'Block', confidence: 'sure' })).status).toBe(400);
    expect((await sam.req('POST', `/api/reviews/${id}/answer`, { line: 'x', confidence: 'low' })).status).toBe(400);

    const answered = await ana.req('POST', `/api/reviews/${id}/answer`, { line: 'Shock the Siren before blocks', why: 'Kaito next turn', confidence: 'medium' });
    expect(answered.status).toBe(200);
    expect(answered.json.reveal).toEqual({ played: reveal.played });
    expect(answered.json.answers).toEqual([expect.objectContaining({ player: 'Ana', first: expect.objectContaining({ line: 'Shock the Siren before blocks', confidence: 'medium' }) })]);
    expect(answered.json.source).toBeUndefined();

    const rest = await ana.req('POST', `/api/reviews/${id}/rest`);
    expect(rest.json.reveal).toEqual(reveal);

    const revised = await ana.req('POST', `/api/reviews/${id}/answer`, { line: 'Take it', confidence: 'low' });
    expect(revised.json.mine.first.line).toBe('Shock the Siren before blocks');
    expect(revised.json.mine.revisions.map((a: any) => a.line)).toEqual(['Take it']);

    // Resolution is the captain's.
    expect((await ana.req('POST', `/api/reviews/${id}/resolve`, { outcome: 'drill' })).status).toBe(403);
    const blindCaptain = await captain.req('GET', `/api/reviews/${id}`);
    expect(blindCaptain.json.reveal).toBeUndefined();
    expect(blindCaptain.json.canResolve).toBe(false);
    const skipped = await captain.req('POST', `/api/reviews/${id}/skip`);
    expect(skipped.json.reveal.played).toHaveLength(1);
    expect(skipped.json.answers).toHaveLength(1);
    expect(skipped.json.source).toMatchObject({ seat: 1 });
    const resolved = await captain.req('POST', `/api/reviews/${id}/resolve`, { outcome: 'drill', note: 'Shock timing drill', owner: 'Ana' });
    expect(resolved.json.resolution).toMatchObject({ outcome: 'drill', note: 'Shock timing drill', owner: 'Ana', by: 'Dave' });
    expect((await captain.req('POST', `/api/reviews/${id}/resolve`, { outcome: 'win' })).status).toBe(400);
  });

  it('keeps raw logs to admins and reports an unavailable position', async () => {
    await signup('Dave');
    const sam = await signup('Sam');
    await legacy('POST', '/api/ingest/decisions?recordId=R-1', new Uint8Array(gzipSync('{"t":"start"}\n')));
    expect((await sam.req('GET', '/api/decisions/R-1/log')).status).toBe(403);
    expect((await sam.req('GET', '/api/export/decisions.jsonl')).status).toBe(403);
    // The team password sends logs but can't read them back; the admin token can.
    expect((await legacy('GET', '/api/decisions/R-1/log')).status).toBe(403);
    expect((await legacy('GET', '/api/export/decisions.jsonl')).status).toBe(403);
    expect((await app.request('/api/decisions/R-1/log', { headers: { authorization: 'Bearer admin-token' } })).status).toBe(200);

    const bad = await sam.req('POST', '/api/reviews', { recordId: 'R-1', ordinal: 9 });
    expect(bad.status).toBe(422);
    expect(bad.json.error).toBe('Position unavailable: Replay could not reach this decision.');
    expect((await sam.req('POST', '/api/reviews', { recordId: 'nope', ordinal: 0 })).status).toBe(404);
  });

  it('says so when the game server is not configured', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'reviews-'));
    app = createApp({ store: new Store(':memory:'), cards, decisionsDir: dir });
    await app.request('/api/ingest/decisions?recordId=R-2', { method: 'POST', body: new Uint8Array(gzipSync('x')) });
    const res = await app.request('/api/review/logs/R-2');
    expect(res.status).toBe(503);
  });
});
