import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';
import { listName, type Hand } from '../shared/hands.ts';

type App = ReturnType<typeof createApp>;

function browser(app: App) {
  const jar = new Map<string, string>();
  return async (method: string, path: string, body?: unknown) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://ws.test${path}`, {
      method,
      headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (v) jar.set(k, v);
    }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}

const engine = async (app: App, body: unknown): Promise<any> => {
  const res = await app.request('/api/ingest/match', { method: 'POST', headers: { 'content-type': 'application/json', authorization: 'Bearer team-secret' }, body: JSON.stringify(body) });
  expect(res.status).toBeLessThan(300);
  return res.json();
};

async function setup() {
  const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
  const sam = browser(app);
  const ana = browser(app);
  await sam('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
  await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });
  const deckId = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.deck.id as string;
  return { app, sam, ana, deckId };
}

// Sam (seat 0) wins game 1 on the play, Ana (seat 1) wins game 2 on the play.
const record = (recordId: string, complete: boolean, games = [{ onPlay: 0, winner: 0 }, { onPlay: 1, winner: 1 }]) => ({
  engine: { name: 'phase-rs', version: '0.1' }, recordId, complete,
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }],
  games,
});

const S = 'Monastery Swiftspear', L = 'Lightning Strike', I = 'Island', M = 'Mountain', O = 'Opt', P = 'Play with Fire';
const sevenA = [I, I, I, I, I, M, M];
const sevenB = [S, S, L, O, I, M, M];

describe('opening hands from the game table', () => {
  it('holds hands sent during a match out of the workspace until the match is complete, then files them with the match result', async () => {
    const { app, sam, ana, deckId } = await setup();
    // Sam mulligans five Islands and keeps six; Ana keeps seven and writes a note at the mulligan.
    expect((await sam('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [sevenA, sevenB], bottom: [S] })).status).toBe(200);
    await ana('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [[S, L, O, P, I, M, M]], bottom: [] });
    await ana('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, note: 'Snap keep.' });

    // Game 1 is over but the match is not: a teammate must not see the hands yet.
    await engine(app, record('ABCD-3-9f2c', false, [{ onPlay: 0, winner: 0 }]));
    expect((await ana('GET', `/api/decks/${deckId}/hands`)).json.hands).toEqual([]);

    await engine(app, record('ABCD-3-9f2c', true));
    const hands: Hand[] = (await ana('GET', `/api/decks/${deckId}/hands`)).json.hands;
    const sams = hands.find((h) => h.player === 'Sam')!;
    const anas = hands.find((h) => h.player === 'Ana')!;
    expect(hands).toHaveLength(2);
    expect(sams).toMatchObject({ source: 'game', game: 1, side: 'play', won: true, opponent: 'Izzet', kept: true, mulligans: 0, seen: [sevenA, sevenB], bottom: [S], note: '' });
    expect(anas).toMatchObject({ source: 'game', game: 1, side: 'draw', won: false, note: 'Snap keep.' });
  });

  it('keeps Later, notes and tags across a match sent again, and a deleted hand stays deleted', async () => {
    const { app, sam, deckId } = await setup();
    await sam('PUT', '/api/auth/opening-hands', { key: 'WXYZ-1', game: 1, seen: [sevenB], bottom: [] });
    await sam('PUT', '/api/auth/opening-hands', { key: 'WXYZ-1', game: 2, seen: [sevenA], bottom: [] });
    await engine(app, record('WXYZ-1-aa', true));
    // Later on the result screen, after the match is in.
    expect((await sam('PUT', '/api/auth/opening-hands', { key: 'WXYZ-1', game: 1, later: true })).json).toMatchObject({ later: true, filed: true });
    let hands: Hand[] = (await sam('GET', `/api/decks/${deckId}/hands`)).json.hands;
    const g1 = hands.find((h) => h.game === 1)!;
    const g2 = hands.find((h) => h.game === 2)!;
    expect(g1.later).toBe(true);
    // A note written in the workspace clears Later and is what the table shows.
    await sam('PATCH', `/api/hands/${g1.id}`, { note: 'Two-drop heavy, fine on the play.', tags: ['Close call'] });
    expect((await sam('GET', '/api/auth/opening-hands?key=WXYZ-1')).json[0]).toMatchObject({ game: 1, note: 'Two-drop heavy, fine on the play.', later: false });
    await sam('DELETE', `/api/hands/${g2.id}`);

    // The engine sends the match again with game 1 now a draw.
    await engine(app, record('WXYZ-1-aa', true, [{ onPlay: 0, winner: null as unknown as number }, { onPlay: 1, winner: 1 }]));
    hands = (await sam('GET', `/api/decks/${deckId}/hands`)).json.hands;
    expect(hands).toHaveLength(1);
    expect(hands[0]).toMatchObject({ id: g1.id, note: 'Two-drop heavy, fine on the play.', tags: ['Close call'] });
    expect(hands[0].won).toBeUndefined();
    expect(hands[0].later).toBeUndefined();
  });

  it('files a note sent from the result screen onto the filed hand', async () => {
    const { app, sam, deckId } = await setup();
    await sam('PUT', '/api/auth/opening-hands', { key: 'QRST-2', game: 2, seen: [sevenA, sevenB], bottom: [M] });
    await engine(app, record('QRST-2-bb', true));
    await sam('PUT', '/api/auth/opening-hands', { key: 'QRST-2', game: 2, note: 'Should have kept the Islands on the draw.' });
    const [h] = (await sam('GET', `/api/decks/${deckId}/hands`)).json.hands as Hand[];
    expect(h).toMatchObject({ game: 2, side: 'draw', won: false, note: 'Should have kept the Islands on the draw.', bottom: [M] });
    // The cards stay as filed.
    await sam('PUT', '/api/auth/opening-hands', { key: 'QRST-2', game: 2, seen: [sevenB], bottom: [] });
    expect(((await sam('GET', `/api/decks/${deckId}/hands`)).json.hands as Hand[])[0].seen).toEqual([sevenA, sevenB]);
    expect((await sam('GET', '/api/auth/opening-hands?key=QRST-2')).json[0]).toMatchObject({ seen: [sevenA, sevenB], bottom: [M] });
  });

  it('saves a note only over the note it was written from; a changed note answers 409 with the saved row', async () => {
    // Outside review 2026-12-17: a box opened from the page's cached note took typing, and the
    // save replaced a newer note written in another tab.
    const { app, sam, deckId } = await setup();
    const put = (body: object) => sam('PUT', '/api/auth/opening-hands', { key: 'WXYZ-1', game: 1, ...body });
    expect((await put({ note: 'First', noteBase: '' })).json).toMatchObject({ note: 'First' });
    expect((await put({ note: 'First + second tab', noteBase: 'First' })).status).toBe(200);
    const stale = await put({ note: 'First + my edit', noteBase: 'First', later: true });
    expect(stale.status).toBe(409);
    expect(stale.json.hand).toMatchObject({ note: 'First + second tab', later: false });
    expect((await sam('GET', '/api/auth/opening-hands?key=WXYZ-1')).json[0]).toMatchObject({ note: 'First + second tab', later: false });
    // A first note for a game the workspace has nothing for: the base is empty.
    expect((await sam('PUT', '/api/auth/opening-hands', { key: 'WXYZ-1', game: 2, note: 'x', noteBase: 'old' })).status).toBe(409);
    // A list of bases: either may be the saved note.
    expect((await put({ note: 'First + second tab, more', noteBase: ['First + other', 'First + second tab'] })).status).toBe(200);
    expect((await put({ note: 'nope', noteBase: [] })).status).toBe(400);
    // Without a base (an older table), a note still replaces.
    expect((await put({ note: 'Plain' })).status).toBe(200);
    // Once filed, the base is compared with the hand record's note, which the Hands tab edits.
    await put({ seen: [sevenA], bottom: [] });
    await engine(app, record('WXYZ-1-aa', true));
    const [h] = (await sam('GET', `/api/decks/${deckId}/hands`)).json.hands as Hand[];
    expect((await sam('PATCH', `/api/hands/${h.id}`, { note: 'Edited on the Hands tab' })).status).toBe(200);
    expect((await put({ note: 'Plain, more', noteBase: 'Plain' })).status).toBe(409);
    expect((await put({ note: 'Edited on the Hands tab, more', noteBase: 'Edited on the Hands tab' })).json).toMatchObject({ note: 'Edited on the Hands tab, more' });
    expect(((await sam('GET', `/api/decks/${deckId}/hands`)).json.hands as Hand[])[0].note).toBe('Edited on the Hands tab, more');
  });

  it('answers each player with only their own hands, and refuses hands the table could not have seen', async () => {
    const { app, sam, ana } = await setup();
    await sam('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, seen: [sevenB], bottom: [] });
    expect((await ana('GET', '/api/auth/opening-hands?key=ABCD-3')).json).toEqual([]);
    expect((await sam('GET', '/api/auth/opening-hands?key=ABCD-3')).json).toHaveLength(1);
    const nobody = browser(app);
    expect((await nobody('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, note: 'x' })).status).toBe(401);
    const bad = async (body: Record<string, unknown>, msg: RegExp) => {
      const r = await sam('PUT', '/api/auth/opening-hands', { key: 'ABCD-3', game: 1, ...body });
      expect(r.status, JSON.stringify(body)).toBe(400);
      expect(r.json.error).toMatch(msg);
    };
    await bad({ key: 'not a key' }, /key must be/);
    await bad({ seen: [[S, L, O]] }, /seven card names/);
    await bad({ seen: [sevenB], bottom: [S] }, /More cards on the bottom/);
    await bad({ seen: [sevenA, sevenB], bottom: [P] }, /from the kept hand/);
    await bad({ seen: [sevenA, sevenB], bottom: [S], mulligans: 6 }, /more than 6 mulligans/);
    await bad({ later: 'yes' }, /later must be true or false/);
  });

  it('spells a two-faced card the way the list does', () => {
    const pool = [{ name: 'Fable of the Mirror-Breaker // Reflection of Kiki-Jiki' }, { name: 'Island' }];
    expect(listName('Fable of the Mirror-Breaker', pool)).toBe('Fable of the Mirror-Breaker // Reflection of Kiki-Jiki');
    expect(listName('island', pool)).toBe('Island');
    expect(listName('Unknown Card', pool)).toBe('Unknown Card');
  });
});
