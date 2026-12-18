// Adversarial review 2026-12-18, area "saved data" (SD-01, SD-05, SD-06, SD-07).
// Each test asserts the correct behaviour, so it fails on 749cb7f0 and passes after a fix.
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

type Jar = { cookie: string };
const team = { authorization: 'Bearer team-secret' };
const other = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');

async function setup() {
  const store = new Store(':memory:');
  const app = createApp({ store, cards, teamPassword: 'team-secret', decisionsDir: mkdtempSync(path.join(tmpdir(), 'sd-')), auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test' } });
  const call = async (jar: Jar | null, method: string, p: string, body?: unknown, headers: Record<string, string> = {}) => {
    const res = await app.request(`http://ws.test${p}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar?.cookie ? { cookie: jar.cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
    const sc = res.headers.getSetCookie()[0];
    if (sc && jar) jar.cookie = sc.split(';')[0];
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
  const dave: Jar = { cookie: '' }, sam: Jar = { cookie: '' }, ana: Jar = { cookie: '' };
  for (const [jar, name] of [[dave, 'Dave'], [sam, 'Sam'], [ana, 'Ana']] as const) {
    expect((await call(jar, 'POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  }
  const ours = (await call(sam, 'POST', '/api/decks', { name: 'Izzet Prowess', format: 'standard', text: izzet, kind: 'ours' })).json;
  const gauntlet = (await call(sam, 'POST', '/api/decks', { name: 'Other', format: 'standard', text: other, kind: 'gauntlet' })).json;
  const ingest = (rec: unknown) => call(null, 'POST', '/api/ingest/match', rec, team);
  return { app, store, call, dave, sam, ana, ours, gauntlet, ingest };
}
const record = (recordId: string, over: Record<string, unknown> = {}) => ({
  engine: { name: 'phase-rs', version: '0.145.0' }, recordId, complete: true, format: 'standard',
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: other }],
  games: [{ number: 1, onPlay: 0, winner: 0 }, { number: 2, onPlay: 1, winner: 1 }, { number: 3, onPlay: 0, winner: 0 }],
  ...over,
});
/** Sam hosts a counted lobby game with `versionId`, Ana joins with the gauntlet list, the game starts. */
async function lobbyGame(t: Awaited<ReturnType<typeof setup>>, versionId: string) {
  const h = await t.call(t.sam, 'POST', '/api/play', { versionId, opponent: 'teammate', host: true, match: 'bo3', mode: 'counted' });
  expect(h.status).toBe(200);
  const code = new URL(h.json.url).searchParams.get('code')!;
  await t.call(t.sam, 'POST', '/api/auth/lobby', { id: h.json.game.id, status: 'waiting' });
  expect((await t.call(t.ana, 'POST', '/api/play', { versionId: t.gauntlet.version.id, opponent: 'teammate', join: h.json.game.id })).status).toBe(200);
  await t.call(t.sam, 'POST', '/api/auth/lobby', { id: h.json.game.id, status: 'started' });
  return code;
}

describe('SD-01: a lobby match is filed under the deck version its player picked', () => {
  it('stays on the host\'s deck when a teammate registered the same 75 as another deck later', async () => {
    const t = await setup();
    const copy = (await t.call(t.ana, 'POST', '/api/decks', { name: 'Ana test copy', format: 'standard', text: izzet, kind: 'ours' })).json;
    expect(copy.deck.id).not.toBe(t.ours.deck.id);
    const code = await lobbyGame(t, t.ours.version.id);
    const r = await t.ingest(record(`${code}-1-aa`));
    expect(r.status).toBe(201);
    expect(t.store.get<any>('sessions', r.json.sessionId).mode).toBe('counted');
    const m = t.store.get<any>('matches', r.json.matchId);
    // Sam picked "Izzet Prowess" v1 on the Play sheet; the counted result belongs to that deck.
    expect(t.store.get<any>('decks', t.store.get<any>('versions', m.aVersionId).deckId).name).toBe('Izzet Prowess');
    expect(m.aVersionId).toBe(t.ours.version.id);
  });

  it('stays on the main line when someone started a variant (an event list) from the same list', async () => {
    const t = await setup();
    // A variant starts as a copy of the list it is made from (as an event list does).
    const variant = await t.call(t.ana, 'POST', `/api/decks/${t.ours.deck.id}/versions`, { text: izzet, variant: 'PT Ana', newVariant: true });
    expect(variant.status).toBe(201);
    const code = await lobbyGame(t, t.ours.version.id);
    const r = await t.ingest(record(`${code}-1-bb`));
    const m = t.store.get<any>('matches', r.json.matchId);
    expect(t.store.get<any>('versions', m.aVersionId).variant).toBeUndefined();
    expect(m.aVersionId).toBe(t.ours.version.id);
  });
});

describe('SD-05: what the team changed on a filed match survives later saves', () => {
  it('keeps a loss reason corrected in the workspace when anyone saves another note for that match', async () => {
    const t = await setup();
    await t.call(t.ana, 'PUT', '/api/auth/game-notes', { key: 'ABCD-1', game: 1, note: 'Flooded', lossReason: 'Matchup' });
    const { json: { matchId } } = await t.ingest(record('ABCD-1-ff'));
    const games = t.store.get<any>('matches', matchId).games;
    expect(games[0].lossReason).toBe('Matchup');
    games[0].lossReason = 'Correct lines';
    expect((await t.call(t.sam, 'PATCH', `/api/matches/${matchId}`, { games })).status).toBe(200);
    // Sam writes a note on game 3. Game 1's reason is none of that save's business.
    await t.call(t.sam, 'PUT', '/api/auth/game-notes', { key: 'ABCD-1', game: 3, note: 'gg' });
    expect(t.store.get<any>('matches', matchId).games[0].lossReason).toBe('Correct lines');
  });

  it('keeps the opponent deck the team set when the game server sends the record again', async () => {
    const t = await setup();
    const { json: { matchId } } = await t.ingest(record('BBBB-1-ff'));
    const patched = await t.call(t.sam, 'PATCH', `/api/matches/${matchId}`, { bDeck: 'Dimir Midrange' });
    expect(patched.status).toBe(200);
    const again = await t.ingest(record('BBBB-1-ff'));
    expect(again.json.created).toBe(false);
    // app.ts says: "Keep what the team already added: loss tags, notes, the opponent's archetype."
    expect(t.store.get<any>('matches', matchId).bDeckId).toBe(patched.json.bDeckId);
  });
});

describe('SD-06: a match deleted and filed again gets its notes back', () => {
  it('attaches the players\' game notes to the re-filed match', async () => {
    const t = await setup();
    await t.call(t.ana, 'PUT', '/api/auth/game-notes', { key: 'CCCC-1', game: 1, note: 'Flooded', lossReason: 'Matchup' });
    const first = await t.ingest(record('CCCC-1-ff'));
    expect(t.store.get<any>('matches', first.json.matchId).games[0].note).toBe('Ana: Flooded');
    expect((await t.call(t.dave, 'DELETE', `/api/matches/${first.json.matchId}`)).status).toBe(200);
    // The game server's outbox delivers at least once: the same record can arrive again.
    const again = await t.ingest(record('CCCC-1-ff'));
    expect(again.json.created).toBe(true);
    expect(t.store.get<any>('matches', again.json.matchId).games[0]).toMatchObject({ note: 'Ana: Flooded', lossReason: 'Matchup' });
  });
});

describe('SD-07: two saves of a sideboard guide at the same moment', () => {
  it('keeps both matchups\' changes, or answers one of them 409', async () => {
    const t = await setup();
    const g = (await t.call(t.sam, 'POST', '/api/guides', { deckVersionId: t.ours.version.id, branches: [
      { id: 'b1', opponent: 'Dimir', side: 'either', ins: [], outs: [], note: 'one' },
      { id: 'b2', opponent: 'Gruul', side: 'either', ins: [], outs: [], note: 'two' },
    ] })).json;
    const [b1, b2] = g.branches;
    // Sam edits the Dimir matchup while Ana edits the Gruul one; the requests overlap.
    const [a, b] = await Promise.all([
      t.call(t.sam, 'PATCH', `/api/guides/${g.id}`, { branch: { ...b1, note: 'Sam was here' }, base: b1 }),
      t.call(t.ana, 'PATCH', `/api/guides/${g.id}`, { branch: { ...b2, note: 'Ana was here' }, base: b2 }),
    ]);
    const saved = t.store.get<any>('guides', g.id).branches.map((x: any) => x.note);
    const both = saved.includes('Sam was here') && saved.includes('Ana was here');
    // Either both edits are kept, or the one that lost was told so.
    expect(both || a.status === 409 || b.status === 409, `saved ${JSON.stringify(saved)}, answers ${a.status}/${b.status}`).toBe(true);
  });
});
