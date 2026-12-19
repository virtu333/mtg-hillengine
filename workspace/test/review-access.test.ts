/**
 * Adversarial review 2026-12-18, area "hidden-after" (replays, blind Review, workspace reads).
 * Each test asserts the behaviour a player would expect; all of them FAIL at 749cb7f0.
 *
 *   HA-01  A made-up "finished" match sent by a signed-in player (POST /api/ingest/match takes any
 *          profile session, not only the game server) files a live match's opening hands and
 *          game notes, so the opponent reads them mid-match.
 *   HA-02  "Players only" replays are still readable by any teammate through Review
 *          (decision index, picked positions with their reveal, the daily queue).
 *   HA-03  Any signed-in teammate can re-send a match record and rewrite who played it, which
 *          opens a players-only replay (and the right to change it) to whoever sent it.
 */
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync, gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import type { Match } from '../shared/model.ts';
import { cards, izzet } from './fixtures.ts';

type App = ReturnType<typeof createApp>;
/** The shared team password. Every teammate knows it: it is the invite code they joined with. */
const TEAM = 'team-secret';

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
    return { status: res.status, json };
  };
  /** A request with this browser's cookies and a body of any kind (a slow stream). */
  const raw = (method: string, p: string, body: BodyInit) => app.request(`http://${host}${p}`, {
    method,
    headers: { host, 'content-type': 'application/json', cookie: [...jar].map(([k, v]) => `${k}=${v}`).join('; ') },
    body,
    // @ts-expect-error Node's fetch needs this for a stream body.
    duplex: 'half',
  });
  return { req, raw };
}

async function signup(app: App, name: string) {
  const b = browser(app);
  const r = await b.req('POST', '/api/auth/signup', { name, password: 'long enough', invite: TEAM });
  expect(r.status).toBe(201);
  return b;
}

/** What anyone holding only the team password can send: the documented "ingest" scope. */
const withTeamPassword = (app: App, p: string, body: unknown, gz = false) => app.request(`http://ws.test${p}`, {
  method: 'POST',
  headers: { host: 'ws.test', authorization: `Bearer ${TEAM}`, 'content-type': gz ? 'application/gzip' : 'application/json' },
  body: gz ? new Uint8Array(gzipSync(String(body))) : JSON.stringify(body),
});

const record = (recordId: string, seats: [string, string], games = [{ onPlay: 0, winner: 0 }]) => ({
  engine: { name: 'phase-rs', version: '0.9' }, recordId, complete: true,
  seats: [{ player: seats[0], deck: izzet }, { player: seats[1], deck: izzet }], games,
});

// ---------- a fake Phase server for Review ----------
const SECRET_HAND = [{ r: 'o1', name: 'Lightning Strike' }, { r: 'o2', name: 'Negate' }];
const seatPrompt = (seat: number) => ({
  v: 1,
  board: {
    game: 1, turn: 3, phase: 'PreCombatMain', your_turn: true, decision: 'Priority',
    you: { life: 20, library: 50, hand_count: 2, hand: seat === 0 ? SECRET_HAND : [{ r: 'o9', name: 'Opt' }], graveyard: [], exile: [], battlefield: [] },
    opponent: { life: 20, library: 50, hand_count: 1, hand: [], graveyard: [], exile: [], battlefield: [] },
    stack: [],
  },
  history: [],
});
const reveal = { played: [{ turn: 3, phase: 'PreCombatMain', text: 'You cast Lightning Strike' }], continuation: [{ turn: 3, phase: 'End', text: 'Opponent loses 3 life' }], game_result: 'won' };
const fakePhase = (async (url: string) => {
  if (url.includes('/review/index')) {
    return Response.json({ build: 'abc', decisions: [
      // A long think by seat 0: the daily queue ranks it.
      { ordinal: 0, line: 3, actor: 0, game: 1, turn: 3, phase: 'PreCombatMain', prompt: 'Priority', label: 'Cast Lightning Strike', verified: true, ms: 90_000 },
      { ordinal: 1, line: 4, actor: 1, game: 1, turn: 3, phase: 'PreCombatMain', prompt: 'Priority', label: 'Pass', verified: true, ms: 900 },
    ] });
  }
  if (url.includes('/review/position')) {
    const ordinal = Number(new URL(url).searchParams.get('ordinal'));
    const seat = ordinal === 0 ? 0 : 1;
    return Response.json({ ordinal, line: 3 + ordinal, seat, prompt: seatPrompt(seat), reveal });
  }
  return Response.json({ v: 1, steps: [], frames: [] });
}) as unknown as typeof fetch;

function workspace(gameServerToken?: string) {
  const dir = mkdtempSync(path.join(tmpdir(), 'ha-'));
  const store = new Store(':memory:');
  const app = createApp({
    store, cards, teamPassword: TEAM, decisionsDir: dir,
    auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test', gameServerToken },
    phase: { url: 'http://phase.internal:9374', token: TEAM, fetch: fakePhase, queue: { perDay: 2 } },
  });
  return { app, store };
}

describe('HA-01: a live match\'s opening hands stay hidden until the match is over', () => {
  it('a seat that sends a made-up finished match for the live game does not get the other seat\'s opening hand', async () => {
    const { app } = workspace();
    await signup(app, 'Dave'); // first profile: admin
    const sam = await signup(app, 'Sam');
    const ana = await signup(app, 'Ana');
    const deckId = (await sam.req('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.deck.id as string;

    // Game 1 of ABCD-3 is being played. Each table sent its kept seven, as the game table does at the keep.
    const samsSeven = ['Monastery Swiftspear', 'Monastery Swiftspear', 'Lightning Strike', 'Opt', 'Island', 'Mountain', 'Mountain'];
    expect((await sam.req('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [samsSeven], bottom: [] })).status).toBe(200);
    expect((await sam.req('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Holding Strike for their Siren; boarding in Negate.' })).status).toBe(200);
    expect((await ana.req('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [['Opt', 'Opt', 'Island', 'Island', 'Island', 'Mountain', 'Mountain']], bottom: [] })).status).toBe(200);
    // Ana's own table reads only her own hand back.
    expect((await ana.req('GET', '/api/auth/opening-hands?key=ABCD-3')).json).toHaveLength(1);
    expect((await ana.req('GET', `/api/decks/${deckId}/hands`)).json.hands).toEqual([]);

    // Ana, still in game 1, sends a "finished" record for the same game code from her own signed-in
    // browser (no team password, no admin). The game server is the only one that should file matches.
    const fake = await ana.req('POST', '/api/ingest/match', record('ABCD-3-0', ['Sam', 'Ana'], [{ onPlay: 0, winner: 1 }]));
    expect(fake.status).toBeGreaterThanOrEqual(400);
    // Whatever the answer, Sam's hand and note must not reach Ana while the real match is unfinished.
    const hands = (await ana.req('GET', `/api/decks/${deckId}/hands`)).json.hands as { player: string; seen: string[][] }[];
    expect(hands.filter((h) => h.player === 'Sam')).toEqual([]);
    const matches = (await ana.req('GET', '/api/matches')).json as Match[];
    expect(JSON.stringify(matches)).not.toContain('Holding Strike');
  });
});

describe('HA-01: with a key of its own, only the game server files Phase matches', () => {
  const KEY = 'game-server-key';
  const send = (app: App, token: string, p: string, body: unknown, gz = false) => app.request(`http://ws.test${p}`, {
    method: 'POST',
    headers: { host: 'ws.test', authorization: `Bearer ${token}`, 'content-type': gz ? 'application/gzip' : 'application/json' },
    body: gz ? new Uint8Array(gzipSync(String(body))) : JSON.stringify(body),
  });
  /** Game 1 of ABCD-3 is being played and both tables sent their kept seven. */
  async function liveGame() {
    const { app, store } = workspace(KEY);
    await signup(app, 'Dave'); // admin
    const sam = await signup(app, 'Sam');
    const ana = await signup(app, 'Ana');
    const deckId = (await sam.req('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.deck.id as string;
    const seven = ['Monastery Swiftspear', 'Monastery Swiftspear', 'Lightning Strike', 'Opt', 'Island', 'Mountain', 'Mountain'];
    expect((await sam.req('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [seven], bottom: [] })).status).toBe(200);
    expect((await sam.req('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Holding Strike for their Siren.' })).status).toBe(200);
    const samsHands = async () => ((await ana.req('GET', `/api/decks/${deckId}/hands`)).json.hands as { player: string }[]).filter((h) => h.player === 'Sam');
    const notes = async () => JSON.stringify((await ana.req('GET', '/api/matches')).json);
    return { app, store, ana, samsHands, notes };
  }

  it('the team password (the invite code every teammate has) cannot file a Phase match or its log', async () => {
    const t = await liveGame();
    expect((await send(t.app, TEAM, '/api/ingest/match', record('ABCD-3-0', ['Sam', 'Ana']))).status).toBe(403);
    expect((await send(t.app, TEAM, '/api/ingest/decisions?recordId=ABCD-3-0', '{"t":"start"}\n', true)).status).toBe(403);
    expect(t.store.all<Match>('matches')).toEqual([]);
    expect(await t.samsHands()).toEqual([]);
  });

  it('a record from another engine under the live game code releases nothing', async () => {
    const t = await liveGame();
    const other = { ...record('ABCD-3-0', ['Sam', 'Ana']), engine: { name: 'my-script', version: '1' } };
    expect((await send(t.app, TEAM, '/api/ingest/match', other)).status).toBe(201);
    expect(await t.samsHands()).toEqual([]);
    expect(await t.notes()).not.toContain('Holding Strike');
  });

  it('the game server\'s key files the match, and then the hands and notes are the team\'s to read', async () => {
    const t = await liveGame();
    expect((await send(t.app, KEY, '/api/ingest/match', record('ABCD-3-0', ['Sam', 'Ana']))).status).toBe(201);
    expect((await send(t.app, KEY, '/api/ingest/decisions?recordId=ABCD-3-0', '{"t":"start"}\n', true)).status).toBe(201);
    expect(await t.samsHands()).toHaveLength(1);
    expect(await t.notes()).toContain('Holding Strike');
    // The key reads like the team password does, and cannot edit.
    expect((await t.app.request('http://ws.test/api/decks', { headers: { host: 'ws.test', authorization: `Bearer ${KEY}` } })).status).toBe(200);
    expect((await send(t.app, KEY, '/api/decks', { name: 'X', text: izzet })).status).toBe(403);
  });
});

describe('HA-02: "players only" keeps the match\'s hidden cards from teammates everywhere', () => {
  async function playersOnly() {
    const { app, store } = workspace();
    const dave = await signup(app, 'Dave'); // admin
    const sam = await signup(app, 'Sam');
    await signup(app, 'Ana');
    const kim = await signup(app, 'Kim');
    expect((await withTeamPassword(app, '/api/ingest/match', record('PRIV-1-aa', ['Sam', 'Ana']))).status).toBe(201);
    expect((await withTeamPassword(app, '/api/ingest/decisions?recordId=PRIV-1-aa', '{"t":"start"}\n', true)).status).toBe(201);
    const m = store.all<Match>('matches').find((x) => x.engine?.recordId === 'PRIV-1-aa')!;
    expect((await sam.req('PUT', `/api/matches/${m.id}/replay-access`, { access: 'players' })).json).toEqual({ access: 'players' });
    // The replay itself is refused, in every view.
    for (const view of ['both', '0', '1']) expect((await kim.req('GET', `/api/auth/replay?record=PRIV-1-aa&view=${view}`)).status).toBe(403);
    return { app, store, dave, kim };
  }

  it('a teammate cannot list the match\'s decisions or pick positions from it', async () => {
    const { kim } = await playersOnly();
    // The decision index is the whole game, action by action.
    const index = await kim.req('GET', '/api/review/logs/PRIV-1-aa');
    expect(index.status).toBe(403);
    // Picking a decision returns that seat's hand and what was played next; one pick per seat is both hands.
    const picked = await kim.req('POST', '/api/reviews', { recordId: 'PRIV-1-aa', ordinal: 0, line: 3 });
    expect(picked.status).toBe(403);
    expect(JSON.stringify(picked.json)).not.toContain('Negate');
  });

  it('the daily queue does not hand the match\'s positions to teammates', async () => {
    const { dave, kim } = await playersOnly();
    expect((await dave.req('POST', '/api/review/queue/fill')).status).toBe(200);
    const mine = (await kim.req('GET', '/api/reviews')).json as { id: string }[];
    const seen = await Promise.all(mine.map((r) => kim.req('GET', `/api/reviews/${r.id}`)));
    // Sam's hand at his decision must not be in anything Kim is asked.
    expect(JSON.stringify(seen.map((r) => r.json))).not.toContain('Negate');
  });
});

describe('HA-03: a teammate cannot change who played a filed match', () => {
  it('a record sent again with other names leaves the match and its players-only replay alone', async () => {
    const { app, store } = workspace();
    await signup(app, 'Dave'); // admin
    const sam = await signup(app, 'Sam');
    await signup(app, 'Ana');
    const kim = await signup(app, 'Kim');
    expect((await withTeamPassword(app, '/api/ingest/match', record('PRIV-1-aa', ['Sam', 'Ana']))).status).toBe(201);
    expect((await withTeamPassword(app, '/api/ingest/decisions?recordId=PRIV-1-aa', '{"t":"start"}\n', true)).status).toBe(201);
    const id = store.all<Match>('matches').find((x) => x.engine?.recordId === 'PRIV-1-aa')!.id;
    expect((await sam.req('PUT', `/api/matches/${id}/replay-access`, { access: 'players' })).status).toBe(200);
    expect((await kim.req('GET', '/api/auth/replay?record=PRIV-1-aa&view=both')).status).toBe(403);

    // Kim sends the same record id (it is on the Matches page) naming herself as seat 0,
    // from her own signed-in browser.
    await kim.req('POST', '/api/ingest/match', record('PRIV-1-aa', ['Kim', 'Ana']));

    expect(store.get<Match>('matches', id)).toMatchObject({ aPlayer: 'Sam', bPlayer: 'Ana' });
    expect((await kim.req('GET', '/api/auth/replay?record=PRIV-1-aa&view=both')).status).toBe(403);
    expect((await kim.req('PUT', `/api/matches/${id}/replay-access`, { access: 'team' })).status).toBe(403);

    // The same with the team password: a record sent again does not change who played the match.
    expect((await withTeamPassword(app, '/api/ingest/match', record('PRIV-1-aa', ['Kim', 'Ana']))).status).toBe(200);
    expect(store.get<Match>('matches', id)).toMatchObject({ aPlayer: 'Sam', bPlayer: 'Ana' });
    expect((await kim.req('GET', '/api/auth/replay?record=PRIV-1-aa&view=both')).status).toBe(403);
  });
});

/**
 * Outside review of PR 198 (2026-12-19): a "players only" match's Review positions, decision
 * index and queue must stay the players' after the match is deleted, and a record sent again
 * must not reopen it. Changing who may watch must not write over an edit made meanwhile.
 */
describe('a deleted players-only match stays the players\'', () => {
  async function pickedThenDeleted() {
    const { app, store } = workspace();
    const dave = await signup(app, 'Dave'); // admin
    const sam = await signup(app, 'Sam');
    await signup(app, 'Ana');
    const kim = await signup(app, 'Kim');
    expect((await withTeamPassword(app, '/api/ingest/match', record('PRIV-2-bb', ['Sam', 'Ana']))).status).toBe(201);
    expect((await withTeamPassword(app, '/api/ingest/decisions?recordId=PRIV-2-bb', '{"t":"start"}\n', true)).status).toBe(201);
    const m = store.all<Match>('matches').find((x) => x.engine?.recordId === 'PRIV-2-bb')!;
    expect((await sam.req('PUT', `/api/matches/${m.id}/replay-access`, { access: 'players' })).status).toBe(200);
    // Sam picks his own decision for Review: the position shows his hand.
    const picked = await sam.req('POST', '/api/reviews', { recordId: 'PRIV-2-bb', ordinal: 0, line: 3 });
    expect(picked.status).toBe(201);
    expect(JSON.stringify(picked.json)).toContain('Negate');
    expect((await kim.req('GET', `/api/reviews/${picked.json.id}`)).status).toBe(403);
    expect((await sam.req('DELETE', `/api/matches/${m.id}`)).status).toBe(200);
    return { app, store, dave, sam, kim, reviewId: picked.json.id as string };
  }

  it('a teammate still cannot read its Review position, its decisions or find it in the lists', async () => {
    const { dave, sam, kim, reviewId } = await pickedThenDeleted();
    const one = await kim.req('GET', `/api/reviews/${reviewId}`);
    expect(one.status).toBe(403);
    expect(JSON.stringify(one.json)).not.toContain('Negate');
    expect(JSON.stringify((await kim.req('GET', '/api/reviews')).json)).not.toContain(reviewId);
    expect((await kim.req('GET', '/api/review/logs/PRIV-2-bb')).status).toBe(403);
    expect(JSON.stringify((await kim.req('GET', '/api/review/logs')).json)).not.toContain('PRIV-2-bb');
    expect((await kim.req('POST', '/api/reviews', { recordId: 'PRIV-2-bb', ordinal: 0, line: 3 })).status).toBe(403);
    // The daily queue hands none of it out either.
    expect((await dave.req('POST', '/api/review/queue/fill')).status).toBe(200);
    const mine = (await kim.req('GET', '/api/reviews')).json as { id: string }[];
    const seen = await Promise.all(mine.map((r) => kim.req('GET', `/api/reviews/${r.id}`)));
    expect(JSON.stringify(seen.map((r) => r.json))).not.toContain('Negate');
    // Its players and admins still can.
    expect((await sam.req('GET', `/api/reviews/${reviewId}`)).status).toBe(200);
    expect((await dave.req('GET', `/api/reviews/${reviewId}`)).status).toBe(200);
  });

  it('the record sent again files a match that is still players only', async () => {
    const { app, store, kim } = await pickedThenDeleted();
    expect((await withTeamPassword(app, '/api/ingest/match', record('PRIV-2-bb', ['Sam', 'Ana']))).status).toBe(201);
    expect(store.all<Match>('matches').find((x) => x.engine?.recordId === 'PRIV-2-bb')?.replayAccess).toBe('players');
    expect((await kim.req('GET', '/api/auth/replay?record=PRIV-2-bb&view=both')).status).toBe(403);
    expect((await kim.req('GET', '/api/review/logs/PRIV-2-bb')).status).toBe(403);
  });
});

describe('changing who may watch keeps an edit made while it was sent', () => {
  it('a note saved while the access change\'s body is still arriving is not written over', async () => {
    const { app, store } = workspace();
    await signup(app, 'Dave'); // admin
    const sam = await signup(app, 'Sam');
    expect((await withTeamPassword(app, '/api/ingest/match', record('RACE-1-cc', ['Sam', 'Ana']))).status).toBe(201);
    const id = store.all<Match>('matches').find((x) => x.engine?.recordId === 'RACE-1-cc')!.id;

    // The access change's body arrives slowly; the note edit lands in between.
    let release!: () => void;
    const held = new Promise<void>((r) => { release = r; });
    const body = new ReadableStream<Uint8Array>({
      async pull(ctl) {
        await held;
        ctl.enqueue(new TextEncoder().encode(JSON.stringify({ access: 'players' })));
        ctl.close();
      },
    });
    const access = sam.raw('PUT', `/api/matches/${id}/replay-access`, body);
    await new Promise((r) => setTimeout(r, 20));
    expect((await sam.req('PATCH', `/api/matches/${id}`, { notes: 'They sided in Negate.' })).status).toBe(200);
    release();
    expect((await access).status).toBe(200);

    expect(store.get<Match>('matches', id)).toMatchObject({ notes: 'They sided in Negate.', replayAccess: 'players' });
  });
});
