import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import type { Review } from '../shared/review.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
let store: Store;
const jars: Record<string, string> = {};
const call = async (method: string, path: string, body?: unknown, who?: string, headers: Record<string, string> = {}) => {
  const res = await app.request(`http://ws.test${path}`, {
    method,
    headers: { host: 'ws.test', 'content-type': 'application/json', ...(who && jars[who] ? { cookie: jars[who] } : {}), ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const sc = res.headers.getSetCookie()[0];
  if (sc && who) jars[who] = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json, text };
};
const signUp = async (name: string) => {
  expect((await call('POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' }, name)).status).toBe(201);
};
const bearer = (key: string) => ({ authorization: `Bearer ${key}` });
const newKey = async (who: string, label?: string) => {
  const r = await call('POST', '/api/auth/notes-keys', { label }, who);
  expect(r.status).toBe(201);
  return r.json.key as string;
};
const feed = async (key: string, query = '') => call('GET', `/api/notes/feed${query}`, undefined, undefined, bearer(key));
const rpc = async (key: string, msg: unknown) => call('POST', '/api/notes/mcp', msg, undefined, { accept: 'application/json, text/event-stream', ...bearer(key) });

let versionId = '', oppVersionId = '', sessionId = '';

beforeEach(async () => {
  for (const k of Object.keys(jars)) delete jars[k];
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret' });
  await signUp('Sam'); // first profile: admin
  await signUp('Ana');
  versionId = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet }, 'Sam')).json.version.id;
  oppVersionId = (await call('POST', '/api/decks', { name: 'Mono Green', kind: 'gauntlet', text: izzet }, 'Sam')).json.version.id;
  sessionId = (await call('POST', '/api/sessions', { title: 'Tuesday', mode: 'counted', notes: 'Sweepers felt weak on the draw.' }, 'Sam')).json.id;
  const games = [
    { number: 1, aOnPlay: true, winner: 'b', lossReason: 'Mulligans and draws', note: 'Flooded out.' },
    { number: 2, aOnPlay: false, winner: 'a', note: 'Held up Negate for their sweeper.' },
    { number: 3, aOnPlay: true, winner: 'a' },
  ];
  expect((await call('POST', '/api/matches', { sessionId, aVersionId: versionId, bVersionId: oppVersionId, aPlayer: 'Sam', bPlayer: 'Ana', games, notes: 'Board in Negate.', lossReasons: ['Sideboarding'] }, 'Sam')).status).toBe(201);
  // A match still being played is left out.
  await call('POST', '/api/matches', { sessionId, aVersionId: versionId, bVersionId: oppVersionId, aPlayer: 'Sam', bPlayer: 'Ana', games: [games[0]], complete: false, notes: 'unfinished secret' }, 'Sam');
});

describe('notes keys', () => {
  it('shows a key once, lists it by name only, and lets only its owner revoke it', async () => {
    const key = await newKey('Ana', 'Claude');
    expect(key).toMatch(/^cwn_/);
    const list = (await call('GET', '/api/auth/notes-keys', undefined, 'Ana')).json;
    expect(list).toHaveLength(1);
    expect(list[0].label).toBe('Claude');
    expect(JSON.stringify(list)).not.toContain(key.slice(4));
    expect((await call('GET', '/api/auth/notes-keys', undefined, 'Sam')).json).toEqual([]);
    expect((await call('DELETE', `/api/auth/notes-keys/${list[0].id}`, undefined, 'Sam')).status).toBe(404);
    expect((await feed(key)).status).toBe(200);
    expect((await call('DELETE', `/api/auth/notes-keys/${list[0].id}`, undefined, 'Ana')).status).toBe(200);
    expect((await feed(key)).status).toBe(401);
    expect((await rpc(key, { jsonrpc: '2.0', id: 1, method: 'tools/list' })).status).toBe(401);
  });

  it('caps keys per player and needs a profile to make one', async () => {
    for (let i = 0; i < 5; i++) await newKey('Ana');
    expect((await call('POST', '/api/auth/notes-keys', {}, 'Ana')).status).toBe(400);
    // The team password can't make one or read with one.
    expect((await call('POST', '/api/auth/notes-keys', {}, undefined, bearer('team-secret'))).status).toBe(403);
    expect((await call('GET', '/api/notes/feed', undefined, undefined, bearer('team-secret'))).status).toBe(401);
  });

  it('reads notes and nothing else', async () => {
    const key = await newKey('Ana');
    expect((await call('GET', '/api/decks', undefined, undefined, bearer(key))).status).toBe(401);
    expect((await call('GET', '/api/auth/me', undefined, undefined, bearer(key))).status).toBe(401);
    expect((await call('POST', '/api/sessions', { title: 'x', mode: 'counted' }, undefined, bearer(key))).status).toBe(401);
    expect((await call('POST', '/api/auth/notes-keys', {}, undefined, bearer(key))).status).toBe(401);
    // A key in the URL would sit in request logs: only the header is read.
    expect((await call('GET', `/api/notes/k/${key}/feed`)).status).toBe(401);
    expect((await call('POST', `/api/notes/k/${key}/mcp`, { jsonrpc: '2.0', id: 1, method: 'ping' })).status).toBe(401);
    expect((await call('GET', `/api/notes/feed?key=${key}`)).status).toBe(401);
    expect((await call('GET', '/api/notes/feed')).status).toBe(401);
    expect((await call('GET', '/api/notes/feed', undefined, undefined, bearer('cwn_made-up'))).status).toBe(401);
  });

  it('stops working when an admin disables its owner, and stays revoked when the account comes back', async () => {
    const key = await newKey('Ana');
    const ana = (await call('GET', '/api/auth/accounts', undefined, 'Sam')).json.find((a: any) => a.name === 'Ana');
    expect((await call('PATCH', `/api/auth/accounts/${ana.id}`, { disabled: true }, 'Sam')).status).toBe(200);
    expect((await feed(key)).status).toBe(401);
    expect((await call('PATCH', `/api/auth/accounts/${ana.id}`, { disabled: false }, 'Sam')).status).toBe(200);
    expect((await feed(key)).status).toBe(401);
  });
});

describe('the feed', () => {
  it('carries finished matches with game notes, loss reasons and session notes, and filters them', async () => {
    const key = await newKey('Ana');
    const r = await feed(key);
    expect(r.status).toBe(200);
    expect(r.json.matches).toHaveLength(1);
    const m = r.json.matches[0];
    expect(m).toMatchObject({ players: { a: 'Sam', b: 'Ana' }, decks: { a: 'Izzet v1', b: 'Mono Green v1' }, winner: 'Sam', counted: true, notes: 'Board in Negate.', lossReasons: ['Sideboarding'] });
    expect(m.games[0]).toMatchObject({ onPlay: 'Sam', winner: 'Ana', lossReason: 'Mulligans and draws', note: 'Flooded out.' });
    expect(r.text).not.toContain('unfinished secret');
    expect(r.json.sessions[0].notes).toContain('Sweepers');

    expect((await feed(key, '?search=negate%20sweeper')).json.matches).toHaveLength(1);
    expect((await feed(key, '?search=lifegain')).json.matches).toHaveLength(0);
    expect((await feed(key, '?deck=green&sections=matches')).json).not.toHaveProperty('hands');
    expect((await feed(key, '?player=nobody')).json.matches).toHaveLength(0);
    expect((await feed(key, '?since=2999-01-01')).json.matches).toHaveLength(0);
    expect((await feed(key, '?sections=bogus')).status).toBe(400);
    expect((await feed(key, '?since=yesterday')).status).toBe(400);

    const md = await feed(key, '?as=md');
    expect(md.text).toContain('Sam (Izzet v1) vs Ana (Mono Green v1)');
    expect(md.text).toContain('loss reason: Mulligans and draws');
  });

  it('keeps an asked hand out until the key owner has answered it', async () => {
    const hand = { versionId, opponent: 'Mono Green', side: 'play', game: 1, mulligans: 0, seen: [['Monastery Swiftspear', 'Lightning Strike', 'Opt', 'Play with Fire', 'Island', 'Island', 'Mountain']], kept: true, bottom: [], source: 'dealt', note: 'Snap keep on the play.' };
    const h = (await call('POST', '/api/hands', hand, 'Sam')).json;
    expect((await call('PATCH', `/api/hands/${h.id}`, { asked: true }, 'Sam')).status).toBe(200);
    const anaKey = await newKey('Ana');
    expect((await feed(anaKey, '?sections=hands')).json.hands).toEqual([]);
    // Its owner sees it.
    expect((await feed(await newKey('Sam'), '?sections=hands')).json.hands).toHaveLength(1);
    expect((await call('POST', `/api/hands/${h.id}/answers`, { kept: false, why: 'Too few lands.' }, 'Ana')).status).toBe(200);
    const after = (await feed(anaKey, '?sections=hands')).json.hands;
    expect(after).toHaveLength(1);
    expect(after[0]).toMatchObject({ note: 'Snap keep on the play.', kept: true, teamAnswers: [{ player: 'Ana', kept: false, why: 'Too few lands.' }] });
  });

  it('keeps a Review decision out until the key owner answered it, even for an admin, and shows the rest only after they asked for it', async () => {
    const board = { game: 1, turn: 4, phase: 'DeclareBlockers', your_turn: false, decision: 'DeclareBlockers', you: { life: 12, library: 40, hand_count: 2, hand: [], graveyard: [], exile: [], battlefield: [] }, opponent: { life: 9, library: 41, hand_count: 3, hand: [], graveyard: [], exile: [], battlefield: [] }, stack: [] };
    const ana = store.all<any>('players').find((p) => p.name === 'Ana');
    const review: Review = {
      id: 'r1', recordId: 'ABCD-1-x', logDigest: 'd', ordinal: 3, line: 9, seat: 1, question: 'Block or take it?',
      prompt: { v: 1, board, history: [] }, reveal: { played: [{ turn: 4, phase: 'DeclareBlockers', text: 'No blocks' }], continuation: [{ turn: 5, phase: 'Draw', text: 'Drew a card' }], game_result: 'won' },
      assignedTo: [], createdBy: ana.id, createdAt: new Date().toISOString(),
    };
    store.put('reviews', review);
    const samKey = await newKey('Sam');
    expect((await feed(samKey, '?sections=reviews')).json.reviews).toEqual([]);
    // Whoever picked it knows the answer already.
    expect((await feed(await newKey('Ana'), '?sections=reviews')).json.reviews).toHaveLength(1);
    expect((await call('POST', '/api/reviews/r1/answer', { line: 'Chump with the Swiftspear', why: 'Life matters', confidence: 'medium' }, 'Sam')).status).toBe(200);
    const one = (await feed(samKey, '?sections=reviews')).json.reviews[0];
    expect(one).toMatchObject({ question: 'Block or take it?', played: [{ text: 'No blocks' }], answers: [{ player: 'Sam', first: { line: 'Chump with the Swiftspear' } }] });
    expect(one).not.toHaveProperty('after');
    expect(one).not.toHaveProperty('gameResult');
    expect(JSON.stringify(one)).not.toContain('ABCD');
    await call('POST', '/api/reviews/r1/rest', {}, 'Sam');
    expect((await feed(samKey, '?sections=reviews')).json.reviews[0]).toMatchObject({ after: [{ text: 'Drew a card' }], gameResult: 'won' });
  });
});

describe('Review answers picked from the listed plays', () => {
  it('show the picked play by name in the feed, the text and search, even with no plan written', async () => {
    const board = { game: 1, turn: 3, phase: 'PreCombatMain', your_turn: true, decision: 'Priority', you: { life: 20, library: 40, hand_count: 2, hand: [], graveyard: [], exile: [], battlefield: [] }, opponent: { life: 20, library: 40, hand_count: 5, hand: [], graveyard: [], exile: [], battlefield: [] }, stack: [] };
    const sam = store.all<any>('players').find((p) => p.name === 'Sam');
    store.put('reviews', {
      id: 'r2', recordId: 'EFGH-1-x', logDigest: 'd', ordinal: 2, line: 5, seat: 0, question: 'What now?',
      prompt: { v: 2, board, history: [], choices: { kind: 'plays', plays: [{ key: 'cast:1', label: 'Cast Shock' }, { key: 'pass', label: 'Pass' }] } },
      reveal: { played: [{ turn: 3, phase: 'PreCombatMain', text: 'Passed' }], continuation: [], play: 'pass' },
      assignedTo: [], createdBy: sam.id, createdAt: new Date().toISOString(),
    } as Review);
    const r = await call('POST', '/api/reviews/r2/answer', { play: 'cast:1', line: '', confidence: 'high' }, 'Ana');
    expect(r.status).toBe(200);
    const key = await newKey('Ana');
    const one = (await feed(key, '?sections=reviews')).json.reviews[0];
    expect(one.answers[0].first.play).toBe('Cast Shock');
    expect(one.playedChoice).toBe('Pass');
    expect((await feed(key, '?sections=reviews&search=shock')).json.reviews).toHaveLength(1);
    expect((await feed(key, '?sections=reviews&as=md')).text).toContain('Ana (high): Cast Shock');
  });
});

describe('records written with odd types', () => {
  it('still give a feed: a session saved with a number for notes and date does not break it', async () => {
    await call('POST', '/api/sessions', { title: 'x', mode: 'counted', notes: 5, date: 20250101 }, 'Sam');
    await call('POST', '/api/sessions', { title: 'y', mode: 'counted', notes: 'fine', date: 20250102 }, 'Sam');
    const key = await newKey('Ana');
    const r = await feed(key);
    expect(r.status).toBe(200);
    expect(r.json.sessions.map((s: any) => s.notes)).toContain('5');
    expect((await feed(key, '?as=md')).status).toBe(200);
  });
});

describe('the MCP server', () => {
  it('starts, lists its two read-only tools, and answers a call and a search', async () => {
    const key = await newKey('Ana');
    const init = await rpc(key, { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 't', version: '1' } } });
    expect(init.status).toBe(200);
    expect(init.json.result).toMatchObject({ protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'team-notes' } });
    const unknownVersion = await rpc(key, { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '1999-01-01' } });
    expect(unknownVersion.json.result.protocolVersion).toBe('2025-11-25');
    expect((await rpc(key, { jsonrpc: '2.0', method: 'notifications/initialized' })).status).toBe(202);

    const tools = (await rpc(key, { jsonrpc: '2.0', id: 2, method: 'tools/list' })).json.result.tools;
    expect(tools.map((t: any) => t.name)).toEqual(['get_team_notes', 'search_team_notes']);
    expect(tools.every((t: any) => t.annotations.readOnlyHint)).toBe(true);

    const got = (await rpc(key, { jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'get_team_notes', arguments: { sections: ['matches'] } } })).json.result;
    expect(got.isError).toBeFalsy();
    expect(JSON.parse(got.content[0].text).matches[0].notes).toBe('Board in Negate.');

    const found = (await rpc(key, { jsonrpc: '2.0', id: 4, method: 'tools/call', params: { name: 'search_team_notes', arguments: { query: 'flooded' } } })).json.result;
    expect(JSON.parse(found.content[0].text).matches).toHaveLength(1);

    const bad = (await rpc(key, { jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'get_team_notes', arguments: { sections: ['nope'] } } })).json.result;
    expect(bad.isError).toBe(true);
    expect((await rpc(key, { jsonrpc: '2.0', id: 6, method: 'tools/call', params: { name: 'delete_everything' } })).json.error.code).toBe(-32602);
    expect((await rpc(key, { jsonrpc: '2.0', id: 7, method: 'resources/list' })).json.error.code).toBe(-32601);
    expect((await call('GET', '/api/notes/mcp', undefined, undefined, bearer(key))).status).toBe(405);
  });

  it('refuses batches, so one request cannot build the feed many times, and answers client replies with 202', async () => {
    const key = await newKey('Ana');
    const call1 = { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'get_team_notes', arguments: {} } };
    const batch = await rpc(key, Array.from({ length: 50 }, (_, i) => ({ ...call1, id: i })));
    expect(batch.status).toBe(400);
    expect(batch.json.error.code).toBe(-32600);
    expect((await rpc(key, { jsonrpc: '2.0', id: 9, result: {} })).status).toBe(202);
    expect((await rpc(key, { id: 9, method: 'ping' })).json.error.code).toBe(-32600);
  });

  it('works with the key as a bearer header too', async () => {
    const key = await newKey('Ana');
    const r = await call('POST', '/api/notes/mcp', { jsonrpc: '2.0', id: 1, method: 'ping' }, undefined, bearer(key));
    expect(r.json).toEqual({ jsonrpc: '2.0', id: 1, result: {} });
  });
});
