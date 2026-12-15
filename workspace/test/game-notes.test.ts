import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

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

const engine = async (app: App, path: string, body: unknown): Promise<any> => {
  const res = await app.request(path, { method: 'POST', headers: { 'content-type': 'application/json', authorization: 'Bearer team-secret' }, body: JSON.stringify(body) });
  return res.json();
};

async function setup() {
  const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
  const sam = browser(app);
  const ana = browser(app);
  await sam('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
  await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });
  await sam('POST', '/api/decks', { name: 'Izzet', text: izzet });
  return { app, sam, ana };
}

// Sam (seat 0) wins game 1, Ana (seat 1) wins game 2, Sam wins game 3.
const record = (recordId: string) => ({
  engine: { name: 'phase-rs', version: '0.1' }, recordId, complete: true,
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }],
  games: [{ onPlay: 0, winner: 0 }, { onPlay: 1, winner: 1 }, { onPlay: 0, winner: 0 }],
});

describe('notes from the game table', () => {
  it('holds notes written during the match and files them when the match comes in', async () => {
    const { app, sam, ana } = await setup();
    expect((await sam('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Kept a two-lander,\non the draw.' })).json.filed).toBe(false);
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Flooded.', lossReason: 'Mulligans and draws' });
    // A winner's loss reason is ignored.
    await sam('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 2, note: '', lossReason: 'Correct lines' });
    const { matchId } = await engine(app, '/api/ingest/match', record('ABCD-3-9f2c'));
    const m = (await sam('GET', '/api/matches')).json.find((x: any) => x.id === matchId);
    expect(m.games[0].note).toBe('Sam: Kept a two-lander, on the draw.\nAna: Flooded.');
    expect(m.games[0].lossReason).toBe('Mulligans and draws');
    expect(m.games[1].lossReason).toBe('Correct lines');
  });

  it('files a note written after the match is in, and replaces the writer\'s own line', async () => {
    const { app, sam } = await setup();
    const { matchId } = await engine(app, '/api/ingest/match', record('WXYZ-1-aa'));
    expect((await sam('PUT', '/api/auth/game-notes', { key: 'WXYZ-1', game: 3, note: 'Saga did it.' })).json.filed).toBe(true);
    await sam('PUT', '/api/auth/game-notes', { key: 'WXYZ-1', game: 3, note: 'Saga and Kaito.' });
    const m = (await sam('GET', '/api/matches')).json.find((x: any) => x.id === matchId);
    expect(m.games[2].note).toBe('Sam: Saga and Kaito.');
    expect((await sam('GET', '/api/auth/game-notes?key=WXYZ-1')).json).toEqual([expect.objectContaining({ game: 3, note: 'Saga and Kaito.' })]);
  });

  it('files only the two players\' notes', async () => {
    const { app, sam } = await setup();
    const kim = browser(app);
    await kim('POST', '/api/auth/signup', { name: 'Kim', password: 'long enough', invite: 'team-secret' });
    await kim('PUT', '/api/auth/game-notes', { key: 'QRST-2', game: 1, note: 'Not my match.' });
    await sam('PUT', '/api/auth/game-notes', { key: 'QRST-2', game: 1, note: 'Mine.' });
    const { matchId } = await engine(app, '/api/ingest/match', record('QRST-2-bb'));
    const m = (await sam('GET', '/api/matches')).json.find((x: any) => x.id === matchId);
    expect(m.games[0].note).toBe('Sam: Mine.');
  });

  it('needs a signed-in player and a well-formed key', async () => {
    const { app, sam } = await setup();
    const legacy = await app.request('/api/auth/game-notes', { method: 'PUT', headers: { 'content-type': 'application/json', authorization: 'Bearer team-secret' }, body: JSON.stringify({ key: 'ABCD-3', game: 1, note: 'x' }) });
    expect(legacy.status).toBe(403);
    expect((await sam('PUT', '/api/auth/game-notes', { key: 'ABCD', game: 1, note: 'x' })).status).toBe(400);
    expect((await sam('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'x', lossReason: 'Bad luck' })).status).toBe(400);
  });

  // Outside review 2026-12-15: a table whose first read of the saved note
  // failed (a 502 mid-deploy) sent the picked reason with an empty note.
  it('keeps the saved field a save leaves out', async () => {
    const { app, sam, ana } = await setup();
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Flooded.', lossReason: 'Matchup' });
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, lossReason: 'Mulligans and draws' });
    expect((await ana('GET', '/api/auth/game-notes?key=ABCD-3')).json[0]).toMatchObject({ note: 'Flooded.', lossReason: 'Mulligans and draws' });
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'Flooded twice.' });
    expect((await ana('GET', '/api/auth/game-notes?key=ABCD-3')).json[0]).toMatchObject({ note: 'Flooded twice.', lossReason: 'Mulligans and draws' });
    const { matchId } = await engine(app, '/api/ingest/match', record('ABCD-3-9f2c'));
    const m = (await sam('GET', '/api/matches')).json.find((x: any) => x.id === matchId);
    expect(m.games[0]).toMatchObject({ note: 'Ana: Flooded twice.', lossReason: 'Mulligans and draws' });
    expect((await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1 })).status).toBe(400);
  });

  it('takes a loss reason the player cleared off the filed game', async () => {
    const { app, sam, ana } = await setup();
    const { matchId } = await engine(app, '/api/ingest/match', { engine: { name: 'phase-rs', version: '0.1' }, recordId: 'ABCD-3-9f', complete: true, seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 0 }] });
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'x', lossReason: 'Mulligans and draws' });
    await ana('PUT', '/api/auth/game-notes', { key: 'ABCD-3', game: 1, note: 'x', lossReason: '' });
    const m = (await sam('GET', '/api/matches')).json.find((x: any) => x.id === matchId);
    expect((await ana('GET', '/api/auth/game-notes?key=ABCD-3')).json[0].lossReason).toBeUndefined();
    expect(m.games[0].lossReason).toBeUndefined();
  });
});
