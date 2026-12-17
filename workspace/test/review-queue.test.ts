import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { rankDecisions } from '../server/reviewQueue.ts';
import { Store } from '../server/store.ts';
import type { IndexEntry } from '../shared/review.ts';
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

// A declare-attackers spot (seat 0) and a priority spot, as the Phase server returns them.
const board = (decision: string) => ({
  game: 1, turn: 5, phase: decision === 'Priority' ? 'PreCombatMain' : 'DeclareAttackers', your_turn: true, decision,
  you: { life: 12, library: 30, hand_count: 2, hand: [{ r: 'o1', name: 'Shock' }, { r: 'o2', name: 'Mountain' }], graveyard: [], exile: [], battlefield: [
    { r: 'o3', name: 'Grizzly Bears', types: ['creature'], power: 2, toughness: 2 },
    { r: 'o4', name: 'Raging Goblin', types: ['creature'], power: 1, toughness: 1 },
  ] },
  opponent: { life: 9, library: 30, hand_count: 3, hand: [], graveyard: [], exile: [], battlefield: [{ r: 'o5', name: 'Llanowar Elves', types: ['creature'], power: 1, toughness: 1 }, { r: 'o6', name: 'Teferi, Hero of Dominaria', types: ['planeswalker'], loyalty: 4 }] },
  stack: [],
});
const attackSpot = {
  ordinal: 7, line: 12, seat: 0,
  prompt: { v: 2, board: board('DeclareAttackers'), history: [], choices: { kind: 'attack', attackers: [{ r: 'o3', targets: ['opponent', 'o6'] }, { r: 'o4', targets: ['opponent'] }] } },
  reveal: { played: [{ turn: 5, phase: 'DeclareAttackers', text: 'You attack with Grizzly Bears' }], continuation: [], game_result: 'lost', play: 'attack:o3>opponent' },
};
// Seat 1 blocks: o3 (Gollum, menace) and o4 attack; o5 and o7 may block either. Lone blocks on
// o3 are left out of the legal declarations, as the engine lists them.
const blockSpot = {
  ordinal: 11, line: 20, seat: 1,
  prompt: { v: 2, board: { ...board('DeclareBlockers'), you: { ...board('x').opponent, battlefield: [{ r: 'o5', name: 'Llanowar Elves', types: ['creature'], power: 1, toughness: 1 }, { r: 'o7', name: 'Raging Goblin', types: ['creature'], power: 1, toughness: 1 }] }, opponent: { ...board('x').you, battlefield: [{ r: 'o3', name: 'Gollum, Silent Slinker', types: ['creature'], power: 1, toughness: 1, attacking: true }, { r: 'o4', name: 'Grizzly Bears', types: ['creature'], power: 2, toughness: 2, attacking: true }] } }, history: [],
    choices: { kind: 'block', blockers: [{ r: 'o5', attackers: ['o3', 'o4'] }, { r: 'o7', attackers: ['o3', 'o4'] }],
      declarations: ['block:', 'block:o5>o4', 'block:o7>o4', 'block:o5>o3,o7>o3', 'block:o5>o4,o7>o4'] } },
  reveal: { played: [], continuation: [], play: 'block:o5>o3,o7>o3' },
};
const playSpot = {
  ordinal: 3, line: 6, seat: 0,
  prompt: { v: 2, board: board('Priority'), history: [], choices: { kind: 'plays', plays: [{ key: 'cast:Shock', label: 'Cast Shock' }, { key: 'land:Mountain', label: 'Play Mountain' }, { key: 'pass', label: 'Pass' }] } },
  reveal: { played: [{ turn: 5, phase: 'PreCombatMain', text: 'You cast Shock' }], continuation: [], play: 'cast:Shock' },
};

const decision = (o: Partial<IndexEntry> & { ordinal: number }): IndexEntry =>
  ({ line: o.ordinal + 2, actor: 0, game: 1, turn: 1, phase: 'PreCombatMain', prompt: 'Priority', label: 'x', verified: true, ms: 2000, ...o });

let app: App;
let store: Store;
let positions: number;
let down: boolean;
let positionsDown: boolean;
const TEAM = 'team-secret';

beforeEach(() => {
  const dir = mkdtempSync(path.join(tmpdir(), 'review-queue-'));
  store = new Store(':memory:');
  positions = 0;
  down = false;
  positionsDown = false;
  const fakePhase = (async (url: string, init: RequestInit) => {
    if (down) throw new Error('connection refused');
    // A log whose replay panics on the game server.
    if ((init.body as Uint8Array).length === broken.length) return Response.json({ error: 'replay panicked' }, { status: 500 });
    if (positionsDown && url.includes('/review/position')) return Response.json({ error: 'busy' }, { status: 503 });
    if (url.includes('/review/index')) {
      // Ordinal 7 is a long think; 3 was redone after a takeback of 2; 9 is quick and plain.
      return Response.json({ build: 'abc', decisions: [
        decision({ ordinal: 2, turn: 3, taken_back: true }),
        decision({ ordinal: 3, turn: 3 }),
        decision({ ordinal: 7, turn: 5, prompt: 'DeclareAttackers', ms: 60_000 }),
        decision({ ordinal: 9, turn: 6 }),
      ] });
    }
    positions++;
    return Response.json(url.includes('ordinal=7') ? attackSpot : url.includes('ordinal=11') ? blockSpot : playSpot);
  }) as unknown as typeof fetch;
  app = createApp({ store, cards, teamPassword: TEAM, auth: { adminToken: 'admin-token' }, decisionsDir: dir, phase: { url: 'http://phase.internal', token: TEAM, fetch: fakePhase, queue: { perDay: 2 } } });
});

async function signup(name: string) {
  const b = browser(app);
  const r = await b.req('POST', '/api/auth/signup', { name, password: 'long enough', invite: TEAM });
  expect(r.status).toBe(201);
  return b;
}

const broken = new Uint8Array(gzipSync('{"t":"start","broken":true,"padding":"xxxxxxxxxxxxxxxxxxxxxxxx"}\n'));

async function recordedMatch(recordId: string, aPlayer: string, bPlayer: string, log = new Uint8Array(gzipSync('{"t":"start"}\n'))) {
  const res = await app.request(`/api/ingest/decisions?recordId=${recordId}`, { method: 'POST', headers: { authorization: `Bearer ${TEAM}` }, body: log });
  expect(res.status).toBe(201);
  store.put('matches', { id: `m-${recordId}`, sessionId: 's1', aVersionId: 'v1', aPlayer, bPlayer, games: [{ number: 1, aOnPlay: true, winner: 'b', lossReason: 'flood' }], complete: true, source: 'engine', engine: { name: 'phase-rs', version: '1', recordId }, notes: '', tags: [] });
}

describe('review answers as plays', () => {
  it('counts picked plays, keeps the players of the match out of the count, and files a split once', async () => {
    const dave = await signup('Dave'); // admin
    const team = await Promise.all(['Ana', 'Ben', 'Cal', 'Dee', 'Eve'].map(signup));
    const sam = await signup('Sam'); // played the match
    // The seat keeps the spelling typed at the table; it is still Sam's account.
    await recordedMatch('R-1', 'sam', 'Tom');
    const made = await dave.req('POST', '/api/reviews', { recordId: 'R-1', ordinal: 7, line: 12 });
    expect(made.status).toBe(201);
    const id = made.json.id;

    // The blind view carries the choices but not the play made.
    const [ana, ben, cal, dee, eve] = team;
    const blind = await ana.req('GET', `/api/reviews/${id}`);
    expect(blind.json.prompt.choices).toEqual(attackSpot.prompt.choices);
    expect(JSON.stringify(blind.json)).not.toContain('attack:o3');
    expect(blind.json.spread).toBeUndefined();

    // A pick is required, and must be one of the choices; order of attackers doesn't matter.
    expect((await ana.req('POST', `/api/reviews/${id}/answer`, { line: 'Swing', confidence: 'low' })).status).toBe(400);
    for (const bad of ['attack:o5>opponent', 'attack:o4>o6', 'attack:o3>opponent,o3>o6', 'attack:o3', 'block:']) {
      expect((await ana.req('POST', `/api/reviews/${id}/answer`, { play: bad, confidence: 'low' })).status).toBe(400);
    }
    const a1 = await ana.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o4>opponent,o3>o6', confidence: 'high' });
    expect(a1.status).toBe(200);
    expect(a1.json.mine.first.play).toBe('attack:o3>o6,o4>opponent');
    // What each creature attacks matters (CR 508.1b).
    expect(a1.json.spread).toEqual([{ key: 'attack:o3>o6,o4>opponent', label: 'Grizzly Bears attacks Teferi, Hero of Dominaria, Raging Goblin attacks the opponent', count: 1, players: ['Ana'], played: false }]);
    expect(a1.json.agreement).toBe('open');

    // The match's own player answers, but isn't blind, so isn't counted.
    await sam.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o3>opponent', confidence: 'high' });
    await ben.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o3>opponent', confidence: 'medium' });
    await cal.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:', confidence: 'medium' });
    let view = await cal.req('GET', `/api/reviews/${id}`);
    expect(view.json.spread.map((r: any) => [r.label, r.count, r.played])).toEqual([
      ['Grizzly Bears attacks Teferi, Hero of Dominaria, Raging Goblin attacks the opponent', 1, false], ['Attack with Grizzly Bears', 1, true], ['No attack', 1, false],
    ]);
    expect(store.all('questions')).toHaveLength(0);

    // The fourth blind answer makes it a split (no play has three): one Question, linked.
    const d = await dee.req('POST', `/api/reviews/${id}/answer`, { play: 'other', line: 'Shock first', confidence: 'low' });
    expect(d.json.agreement).toBe('split');
    const qs = store.all<any>('questions');
    expect(qs).toHaveLength(1);
    expect(qs[0].decision).toBe(`#/review/${id}`);
    expect(d.json.splitQuestionId).toBe(qs[0].id);
    // A later answer or a change of mind doesn't open another.
    await eve.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o3>opponent', confidence: 'low' });
    await dee.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o3>opponent', confidence: 'low' });
    expect(store.all('questions')).toHaveLength(1);
    view = await eve.req('GET', `/api/reviews/${id}`);
    expect(view.json.spread[0]).toMatchObject({ key: 'attack:o3>opponent', count: 2, played: true });
  });
});

describe('games against the bot', () => {
  it('keeps the player who sent the log out of the count and out of their own queue', async () => {
    const dave = await signup('Dave');
    const ana = await signup('Ana');
    const sam = await signup('Sam');
    // Sam's game against the bot: no Match, the log row names who played it.
    const res = await app.request('/api/ingest/decisions?recordId=bot-R-2', { method: 'POST', headers: { authorization: `Bearer ${TEAM}` }, body: new Uint8Array(gzipSync('{"t":"start"}\n')) });
    expect(res.status).toBe(201);
    const row = store.all<any>('decisionLogs').find((l) => l.recordId === 'bot-R-2');
    store.put('decisionLogs', { ...row, player: 'sam', bot: 'VeryHard' });

    const made = await dave.req('POST', '/api/reviews', { recordId: 'bot-R-2', ordinal: 7, line: 12 });
    expect(made.status).toBe(201);
    const id = made.json.id;
    await sam.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:o3>opponent', confidence: 'high' });
    const a = await ana.req('POST', `/api/reviews/${id}/answer`, { play: 'attack:', confidence: 'high' });
    expect(a.json.spread.map((r: any) => [r.key, r.count])).toEqual([['attack:', 1]]);

    await dave.req('POST', '/api/review/queue/fill');
    const queued = store.all<any>('reviews').filter((r) => r.recordId === 'bot-R-2');
    const samId = store.all<any>('players').find((p) => p.name === 'Sam').id;
    expect(queued.length).toBeGreaterThan(0);
    expect(queued.every((r) => !r.assignedTo.includes(samId))).toBe(true);
  });
});

describe('blocks picked as a whole', () => {
  it('refuses a block the rules don’t allow together, such as one blocker on a creature with menace', async () => {
    const dave = await signup('Dave');
    const ana = await signup('Ana');
    await recordedMatch('R-1', 'Sam', 'Tom');
    const made = await dave.req('POST', '/api/reviews', { recordId: 'R-1', ordinal: 11, line: 20 });
    expect(made.status).toBe(201);
    const id = made.json.id;
    // Each pair is offered, but a lone blocker on Gollum isn't a legal declaration.
    for (const bad of ['block:o5>o3', 'block:o7>o3', 'block:o5>o3,o7>o4']) {
      expect((await ana.req('POST', `/api/reviews/${id}/answer`, { play: bad, confidence: 'low' })).status).toBe(400);
    }
    const ok = await ana.req('POST', `/api/reviews/${id}/answer`, { play: 'block:o7>o3,o5>o3', confidence: 'high' });
    expect(ok.status).toBe(200);
    expect(ok.json.mine.first.play).toBe('block:o5>o3,o7>o3');
    expect(ok.json.spread[0]).toMatchObject({ label: 'Llanowar Elves blocks Gollum, Silent Slinker, Raging Goblin blocks Gollum, Silent Slinker', played: true });
  });
});

describe('the daily queue', () => {
  it('hands each teammate two spots a day from games they did not play, sharing spots so answers pile up', async () => {
    const dave = await signup('Dave');
    for (const n of ['Ana', 'Ben', 'Sam']) await signup(n);
    // Recorded as "sam": the account named Sam played it all the same.
    await recordedMatch('R-1', 'sam', 'Tom');
    // Members can't run it.
    expect((await (await signup('Zed')).req('POST', '/api/review/queue/fill')).status).toBe(403);

    const first = await dave.req('POST', '/api/review/queue/fill');
    expect(first.status).toBe(200);
    expect(first.json.scanned).toBe(1);
    const reviews = store.all<any>('reviews');
    // Two ranked spots (the long think and the redo after a takeback); the quick plain one is left out.
    expect(reviews.map((r) => r.ordinal).sort()).toEqual([3, 7]);
    expect(positions).toBe(2);
    const byName = new Map(store.all<any>('players').map((p) => [p.id, p.name]));
    for (const r of reviews) {
      const asked = r.assignedTo.map((id: string) => byName.get(id)).sort();
      expect(asked).toEqual(['Ana', 'Ben', 'Dave', 'Zed']); // everyone but Sam, who played it
      expect(r.auto.reasons.length).toBeGreaterThan(0);
    }
    expect(reviews.find((r) => r.ordinal === 3).auto.reasons).toContain('after a takeback');
    expect(reviews.find((r) => r.ordinal === 7).auto.reasons).toContain('long think');

    // Run again the same day: nothing new, no more replays.
    const again = await dave.req('POST', '/api/review/queue/fill');
    expect(again.json).toEqual({ scanned: 0, created: 0, assigned: 0 });
    expect(positions).toBe(2);

    // A spot whose split is already public isn't handed to someone new.
    const filed = reviews.find((r) => r.ordinal === 7);
    store.put('reviews', { ...filed, splitQuestionId: 'q1' });
    await signup('Newt');
    await dave.req('POST', '/api/review/queue/fill');
    const newt = store.all<any>('players').find((p) => p.name === 'Newt').id;
    expect(store.get<any>('reviews', filed.id).assignedTo).not.toContain(newt);


    // Why it was picked can say the game was lost, so a reviewer sees it only after answering.
    const list = await dave.req('GET', '/api/reviews');
    expect(list.json.every((r: any) => r.forMe)).toBe(true);
    const blind = await dave.req('GET', `/api/reviews/${reviews[0].id}`);
    expect(JSON.stringify(blind.json)).not.toMatch(/long think|takeback|lost game/);
    const shown = await dave.req('POST', `/api/reviews/${reviews[0].id}/skip`);
    expect(shown.json.source.picked).toBeUndefined(); // not with the play alone: it can say the game was lost
    const rest = await dave.req('POST', `/api/reviews/${reviews[0].id}/rest`);
    expect(rest.json.source.picked.length).toBeGreaterThan(0);
  });
});

describe('the daily queue when the game server is down', () => {
  it('keeps every ranked spot and every unranked match for the next run', async () => {
    const dave = await signup('Dave');
    await signup('Ana');
    await recordedMatch('R-1', 'Sam', 'Tom');
    down = true;
    const r1 = await dave.req('POST', '/api/review/queue/fill');
    expect(r1.json).toMatchObject({ scanned: 0, created: 0 });
    expect(r1.json.error).toBeTruthy();
    expect(store.all('reviewScans')).toHaveLength(0);
    down = false;
    // Ranked, but replays fail: nothing is dropped from the ranking.
    positionsDown = true;
    const r2 = await dave.req('POST', '/api/review/queue/fill');
    expect(r2.json).toMatchObject({ scanned: 1, created: 0 });
    expect(store.all<any>('reviewScans')[0].candidates).toHaveLength(2);
    positionsDown = false;
    await dave.req('POST', '/api/review/queue/fill');
    expect(store.all('reviews')).toHaveLength(2);
    store.delete('reviews', store.all<any>('reviews')[0].id);
    // A removed spot is not made again.
    const r3 = await dave.req('POST', '/api/review/queue/fill');
    expect(r3.json.created).toBe(0);
    expect(store.all('reviews')).toHaveLength(1);
  });
});

describe('a log the game server fails on', () => {
  it('is tried a few times, then set aside, and never holds up the other games', async () => {
    const dave = await signup('Dave');
    await recordedMatch('R-0', 'Sam', 'Tom', broken);
    await recordedMatch('R-1', 'Sam', 'Tom');
    const first = await dave.req('POST', '/api/review/queue/fill');
    expect(first.json).toMatchObject({ scanned: 1, created: 2 });
    for (let i = 0; i < 4; i++) await dave.req('POST', '/api/review/queue/fill');
    expect(store.get<any>('reviewScans', 'R-0')).toMatchObject({ candidates: [], fails: 3 });
  });
});

describe('ranking a log', () => {
  const games = [{ number: 1, aOnPlay: true, winner: 'a' as const, lossReason: 'mana screw' }];
  it('never offers a decision that was taken back, replayed badly, or is not a play, attack or block', () => {
    const ds = [
      decision({ ordinal: 0, ms: 90_000, taken_back: true }),
      decision({ ordinal: 1, ms: 90_000, verified: false }),
      decision({ ordinal: 2, ms: 90_000, prompt: 'MulliganDecision' }),
      decision({ ordinal: 3, ms: 90_000, prompt: 'DeclareBlockers', actor: 1, turn: 2 }),
    ];
    expect(rankDecisions(ds).map((c) => c.ordinal)).toEqual([3]);
  });
  it('judges a long think against the player’s own pace and picks the loser’s last two turns', () => {
    const slow = Array.from({ length: 9 }, (_, i) => decision({ ordinal: i, actor: 1, turn: i + 1, ms: 20_000 }));
    const fast = Array.from({ length: 9 }, (_, i) => decision({ ordinal: 20 + i, actor: 0, turn: i + 1, ms: 1_000 }));
    const ranked = rankDecisions([...slow, decision({ ordinal: 40, actor: 1, turn: 10, ms: 25_000 }), ...fast, decision({ ordinal: 41, actor: 0, turn: 10, ms: 16_000 })], { games });
    // 25 s is normal for the slow player; 16 s is long for the fast one. Seat 1 lost, on the draw: its own turns 8 and 10.
    expect(ranked.find((c) => c.ordinal === 41)?.reasons).toEqual(['long think']);
    expect(ranked.filter((c) => c.reasons.includes('late in a lost game')).map((c) => c.ordinal).sort()).toEqual([40, 7]);
    expect(ranked.some((c) => c.actor === 1 && c.reasons.includes('long think'))).toBe(false);
  });
});
