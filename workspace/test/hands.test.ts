import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';
import { dealSeven, handStats, type Hand } from '../shared/hands.ts';

let app: ReturnType<typeof createApp>;
const jars: Record<string, string> = {};
let as = 'Sam';
const call = async (method: string, path: string, body?: unknown, who = as) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jars[who] ? { cookie: jars[who] } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc) jars[who] = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const signUp = async (name: string) => {
  as = name;
  expect((await call('POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' }, name)).status).toBe(201);
};

// 60: 4 Swiftspear, 4 Strike, 4 Opt, 4 Play with Fire, 22 Island, 22 Mountain. Side: 4 Negate, 4 Abrade, 7 Island.
const S = 'Monastery Swiftspear', L = 'Lightning Strike', I = 'Island', M = 'Mountain', N = 'Negate', A = 'Abrade', O = 'Opt', P = 'Play with Fire';
let deckId = '', versionId = '';

beforeEach(async () => {
  for (const k of Object.keys(jars)) delete jars[k];
  app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
  await signUp('Sam');
  const d = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
  deckId = d.deck.id; versionId = d.version.id;
});

const hand = (over: Record<string, unknown> = {}) => ({ versionId, opponent: 'Mono Green', side: 'play', game: 1, mulligans: 0, seen: [[S, L, O, P, I, I, M]], kept: true, bottom: [], source: 'dealt', ...over });

describe('saving hands', () => {
  it('keeps a seven, a London mulligan with its bottom card, and a hand added from a game with its result', async () => {
    const a = await call('POST', '/api/hands', hand());
    expect(a.status).toBe(201);
    expect(a.json).toMatchObject({ deckId, player: 'Sam', kept: true, opponent: 'Mono Green' });
    const b = await call('POST', '/api/hands', hand({ seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]], bottom: [S] }));
    expect(b.status).toBe(201);
    const c = await call('POST', '/api/hands', hand({ source: 'added', game: 3, mulligans: 1, seen: [[N, A, L, I, M, M, I]], bottom: [A], won: false, note: 'Too slow', tags: ['Close call', 'close call', ' '] }));
    expect(c.status).toBe(201);
    expect(c.json.tags).toEqual(['Close call']);
    expect(c.json.won).toBe(false);
    const list = (await call('GET', `/api/decks/${deckId}/hands`)).json;
    expect(list.hands.map((h: Hand) => h.id)).toEqual([c.json.id, b.json.id, a.json.id]);
    expect(Object.keys(list.cards)).toEqual(expect.arrayContaining([S, L, N, A]));
  });

  it('refuses hands the list could not have dealt or the London rule does not allow', async () => {
    const bad = async (over: Record<string, unknown>, msg: RegExp) => {
      const r = await call('POST', '/api/hands', hand(over));
      expect(r.status, JSON.stringify(over)).toBe(400);
      expect(r.json.error).toMatch(msg);
    };
    await bad({ seen: [[N, L, O, P, I, I, M]] }, /main deck doesn't: Negate/); // sideboard card in game 1
    await bad({ seen: [[S, S, S, S, S, I, M]] }, /5 Monastery Swiftspear \(the list has 4\)/);
    await bad({ seen: [[S, L, O, P, I, I]] }, /seven card names/);
    await bad({ seen: [[S, L, O, P, I, I, 'Black Lotus']] }, /Black Lotus/);
    await bad({ seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]], bottom: [] }, /puts 1 card on the bottom/);
    await bad({ seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]], bottom: [N] }, /must come from the kept hand/);
    await bad({ seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]], bottom: [S, S] }, /puts 1 card/);
    await bad({ kept: false, bottom: [S] }, /puts nothing on the bottom/);
    await bad({ mulligans: 6, seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]] }, /more than 6 mulligans/);
    await bad({ side: 'first' }, /side/);
    await bad({ game: 4 }, /game/);
    await bad({ source: 'game' }, /source/);
    // After sideboarding the 75 is the pool, but not more copies than the 75 has.
    expect((await call('POST', '/api/hands', hand({ game: 2, seen: [[N, N, A, P, I, I, M]] }))).status).toBe(201);
    await bad({ game: 2, seen: [[N, N, N, N, N, I, M]] }, /5 Negate/);
  });

  it('accepts every legal London sequence dealt from the list (fuzzed)', async () => {
    const deck = ['Monastery Swiftspear', 'Lightning Strike', 'Opt', 'Play with Fire'].flatMap((n) => [n, n, n, n]).concat(Array(22).fill(I), Array(22).fill(M));
    let seed = 7;
    const rnd = () => { seed = (seed * 1103515245 + 12345) % 2 ** 31; return seed / 2 ** 31; };
    for (let t = 0; t < 40; t++) {
      const mulls = Math.floor(rnd() * 7);
      const seen = Array.from({ length: mulls + 1 }, () => dealSeven(deck, rnd));
      const last = [...seen.at(-1)!];
      const bottom = Array.from({ length: mulls }, () => last.splice(Math.floor(rnd() * last.length), 1)[0]);
      const r = await call('POST', '/api/hands', hand({ seen, bottom }));
      expect(r.status, JSON.stringify({ seen, bottom })).toBe(201);
    }
  });

  it('edits notes, tags, flags and the result, and only the owner or an admin deletes', async () => {
    const h = (await call('POST', '/api/hands', hand({ source: 'added' }))).json;
    const p = await call('PATCH', `/api/hands/${h.id}`, { note: 'Fine', tags: ['Snap keep'], inGuide: true, won: true });
    expect(p.json).toMatchObject({ note: 'Fine', tags: ['Snap keep'], inGuide: true, won: true });
    expect((await call('PATCH', `/api/hands/${h.id}`, { won: null, inGuide: false })).json).not.toHaveProperty('won');
    // Moving it to game 1 re-checks the cards against the main deck.
    const g2 = (await call('POST', '/api/hands', hand({ game: 2, seen: [[N, A, L, I, M, M, I]] }))).json;
    expect((await call('PATCH', `/api/hands/${g2.id}`, { game: 1 })).status).toBe(400);
    await signUp('Ana');
    expect((await call('DELETE', `/api/hands/${h.id}`)).status).toBe(403);
    as = 'Sam';
    expect((await call('DELETE', `/api/hands/${h.id}`)).json).toEqual({ ok: true });
  });
});

describe('dealing after sideboarding', () => {
  const setGuide = async (branches: unknown[]) => {
    const g = (await call('POST', '/api/guides', { deckVersionId: versionId })).json;
    expect((await call('PATCH', `/api/guides/${g.id}`, { branches })).status).toBe(200);
  };
  const deal = async (q: string) => (await call('GET', `/api/versions/${versionId}/deal?${q}`)).json;
  const tally = (cs: string[]) => cs.reduce((m, n) => ({ ...m, [n]: (m[n] ?? 0) + 1 }), {} as Record<string, number>);

  it('deals game 1 from the main deck and later games from the matching plan', async () => {
    await setGuide([
      { id: 'u', opponent: 'unknown', side: 'either', ins: [], outs: [] },
      { id: 'g', opponent: 'Mono Green', side: 'either', ins: [{ name: N, qty: 2 }], outs: [{ name: O, qty: 2 }] },
      { id: 'gd', opponent: 'Mono Green', side: 'draw', ins: [{ name: A, qty: 4 }], outs: [{ name: P, qty: 4 }] },
      { id: 'gc', opponent: 'Mono Green', side: 'play', condition: 'saw Abrade', ins: [{ name: A, qty: 1 }], outs: [{ name: S, qty: 1 }] },
    ]);
    const g1 = await deal('opponent=Mono%20Green&side=draw&game=1');
    expect(g1.cards).toHaveLength(60);
    expect(g1.plan).toBeNull();
    expect(tally(g1.cards)[O]).toBe(4);
    // The side's own plan wins over the either-side plan; names match without case.
    const draw = await deal('opponent=mono%20green&side=draw&game=2');
    expect(tally(draw.cards)).toMatchObject({ [A]: 4, [O]: 4 });
    expect(tally(draw.cards)[P]).toBeUndefined();
    // On the play the conditional branch is left out, so the either-side plan applies.
    const play = await deal('opponent=Mono%20Green&side=play&game=2');
    expect(tally(play.cards)).toMatchObject({ [N]: 2, [O]: 2, [S]: 4 });
    expect(play.cards).toHaveLength(60);
    // No plan for this opponent: the main deck.
    const other = await deal('opponent=Azorius&side=play&game=2');
    expect(other.plan).toBeNull();
    expect(other.cards).toHaveLength(60);
  });
});

describe('patterns', () => {
  it('counts opening sevens by lands, and wins only for kept hands with a result', () => {
    const isLand = (n: string) => n === I || n === M;
    const h = (seen: string[][], kept: boolean, extra: Partial<Hand> = {}): Hand => ({ id: String(Math.random()), deckId: 'd', versionId: 'v', opponent: 'X', side: 'play', game: 1, mulligans: 0, seen, kept, bottom: [], source: 'dealt', note: '', tags: [], createdAt: '', updatedAt: '', ...extra });
    const two = [S, L, O, P, S, I, M], one = [S, L, O, P, S, L, I], five = [S, L, I, I, I, M, M];
    const st = handStats([
      h([two], true, { source: 'added', won: true }),
      h([one, two], true, { source: 'added', won: false }), // mulliganed a one-lander, kept six
      h([five], false),
      h([two], true, { opponent: 'unknown' }),
      h([one], false, { mulligans: 1 }), // a later seven: not an opening hand
    ], isLand);
    const row = (label: string) => st.byLands.find((r) => r.label === label)!;
    expect(row('2')).toMatchObject({ openers: 2, kept: 2, results: 1, won: 1 });
    expect(row('0 or 1')).toMatchObject({ openers: 1, kept: 0, results: 0 });
    expect(row('5 or more')).toMatchObject({ openers: 1, kept: 0 });
    const x = st.byOpponent.find((r) => r.label === 'X')!;
    expect(x).toMatchObject({ hands: 4, openers: 3, kept: 1, results: 2, won: 1 });
    expect(st.byOpponent.at(-1)!.label).toBe('Unknown');
  });
});

describe('asking the team', () => {
  it('shows the seven blind, reveals after an answer, and keeps one answer per player', async () => {
    const h = (await call('POST', '/api/hands', hand({ seen: [[I, I, I, I, I, M, M], [S, S, L, O, I, M, M]], bottom: [S], note: 'Bottomed a Swiftspear', asked: true }))).json;
    expect((await call('POST', `/api/hands/${h.id}/answers`, { kept: true })).status).toBe(409); // own hand
    await signUp('Ana');
    const list = (await call('GET', '/api/hands/asked')).json;
    expect(list).toHaveLength(1);
    expect(list[0]).toMatchObject({ id: h.id, mulligans: 1, cards: [S, S, L, O, I, M, M], mine: false, answered: false, answers: 0 });
    expect(JSON.stringify(list[0])).not.toMatch(/Bottomed|"kept"|"note"|"bottom"/);
    expect((await call('GET', `/api/hands/${h.id}/reveal`)).status).toBe(403);
    const first = await call('POST', `/api/hands/${h.id}/answers`, { kept: false, why: 'Too few lands' });
    expect(first.json).toMatchObject({ player: 'Sam', kept: true, bottom: [S], note: 'Bottomed a Swiftspear', answers: [{ player: 'Ana', kept: false, why: 'Too few lands' }] });
    const again = await call('POST', `/api/hands/${h.id}/answers`, { kept: true });
    expect(again.json.answers).toEqual([{ player: 'Ana', kept: true }]);
    expect((await call('GET', '/api/hands/asked')).json[0]).toMatchObject({ answered: true, answers: 1 });
    // Taking the question back stops new answers but keeps the old ones.
    as = 'Sam';
    await call('PATCH', `/api/hands/${h.id}`, { asked: false });
    expect((await call('GET', '/api/hands/asked')).json).toEqual([]);
    as = 'Ana';
    expect((await call('POST', `/api/hands/${h.id}/answers`, { kept: true })).status).toBe(409);
  });
});

describe('mulligan notes', () => {
  it('keeps one free text per deck', async () => {
    expect((await call('GET', `/api/decks/${deckId}/mulligan-notes`)).json).toMatchObject({ text: '' });
    await call('PUT', `/api/decks/${deckId}/mulligan-notes`, { text: '  Keep two-landers with Swiftspear.  ' });
    expect((await call('GET', `/api/decks/${deckId}/mulligan-notes`)).json).toMatchObject({ text: 'Keep two-landers with Swiftspear.', by: 'Sam' });
    expect((await call('PUT', `/api/decks/${deckId}/mulligan-notes`, { text: 'x'.repeat(20001) })).status).toBe(400);
  });
});
