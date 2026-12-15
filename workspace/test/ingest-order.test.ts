import { createHash } from 'node:crypto';
import { mkdtempSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync, gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

// Engine records arrive late, twice and out of order (the Phase outbox retries). These walk
// the workspace API the way the Phase server and the team use it.

type App = ReturnType<typeof createApp>;
const call = async (app: App, method: string, url: string, body?: unknown) => {
  const res = await app.request(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
type G = { number: number; onPlay: 0 | 1; winner: 0 | 1 };
const record = (recordId: string, games: G[], complete: boolean, engine = 'phase-rs') => ({
  engine: { name: engine, version: '1' }, recordId, complete, matchWinner: complete ? games.at(-1)!.winner : undefined,
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }], games,
});
const g1: G = { number: 1, onPlay: 0, winner: 1 };
const g2: G = { number: 2, onPlay: 0, winner: 1 };
const matchOf = async (app: App, id: string) => (await call(app, 'GET', '/api/matches')).json.find((m: any) => m.id === id);

describe('engine records sent again', () => {
  it('keeps a finished match when an older, unfinished record of it arrives late', async () => {
    const app = createApp({ store: new Store(':memory:'), cards });
    const done = await call(app, 'POST', '/api/ingest/match', record('ABCD-1-aa', [g1, g2], true));
    expect(done.status).toBe(201);
    const late = await call(app, 'POST', '/api/ingest/match', record('ABCD-1-aa', [g1], false));
    expect(late.status).toBe(200);
    const m = await matchOf(app, done.json.matchId);
    expect(m.complete).toBe(true);
    expect(m.games.map((g: any) => g.number)).toEqual([1, 2]);
    expect(m.winner).toBe('b');
    // A record that knows as much or more still updates the match.
    const again = await call(app, 'POST', '/api/ingest/match', { ...record('ABCD-1-aa', [g1, g2], true), usedManualMode: true });
    expect(again.status).toBe(200);
    expect((await matchOf(app, done.json.matchId)).modeOverride).toBe('exploration');
  });

  it('keeps each game\'s note and loss reason on that game when the record lists games in another order', async () => {
    const app = createApp({ store: new Store(':memory:'), cards });
    const first = await call(app, 'POST', '/api/ingest/match', record('EFGH-1-bb', [g1, g2], true));
    const m = await matchOf(app, first.json.matchId);
    const games = m.games.map((g: any) => ({ aOnPlay: g.aOnPlay, winner: g.winner, ...(g.number === 1 ? { note: 'Flooded out.', lossReason: 'Mulligans and draws' } : {}) }));
    expect((await call(app, 'PATCH', `/api/matches/${m.id}`, { games })).status).toBe(200);

    await call(app, 'POST', '/api/ingest/match', record('EFGH-1-bb', [g2, g1], true));
    const after = await matchOf(app, m.id);
    const byNumber = Object.fromEntries(after.games.map((g: any) => [g.number, g]));
    expect(byNumber[1]).toMatchObject({ note: 'Flooded out.', lossReason: 'Mulligans and draws' });
    expect(byNumber[2].note).toBeUndefined();
    expect(byNumber[2].lossReason).toBeUndefined();
  });

  it('leaves a match on the deck it was filed under when another deck with the same list is registered', async () => {
    const app = createApp({ store: new Store(':memory:'), cards });
    const a = await call(app, 'POST', '/api/decks', { name: 'Izzet Prowess', text: izzet });
    expect(a.status).toBe(201);
    const filed = await call(app, 'POST', '/api/ingest/match', record('IJKL-1-cc', [g1, g2], true));
    const version = (await matchOf(app, filed.json.matchId)).aVersionId;
    expect(version).toBe(a.json.version.id);

    const b = await call(app, 'POST', '/api/decks', { name: 'Izzet Spells', text: izzet });
    expect(b.status).toBe(201);
    await call(app, 'POST', '/api/ingest/match', record('IJKL-1-cc', [g1, g2], true));
    const after = await matchOf(app, filed.json.matchId);
    expect([after.aVersionId, after.bVersionId]).toEqual([version, version]);
    // A new match with that list goes to the newest registration, as before.
    const fresh = await call(app, 'POST', '/api/ingest/match', record('MNOP-1-dd', [g1], true));
    expect((await matchOf(app, fresh.json.matchId)).aVersionId).toBe(b.json.version.id);
  });
});

describe('decision logs from two engines with the same record id', () => {
  const up = (app: App, q: string, text: string) => app.request(`/api/ingest/decisions?${q}`, { method: 'POST', body: new Uint8Array(gzipSync(text)) });
  const read = async (app: App, url: string) => gunzipSync(Buffer.from(await (await app.request(url)).arrayBuffer())).toString();

  it('keeps both logs and pairs each with its own engine\'s match', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'decisions-'));
    const app = createApp({ store: new Store(':memory:'), cards, decisionsDir: dir });
    await call(app, 'POST', '/api/ingest/match', record('QRST-1-ee', [g1], true));
    await call(app, 'POST', '/api/ingest/match', { ...record('QRST-1-ee', [g1], true, 'antikythera'), seats: [{ player: 'Kim', deck: izzet }, { player: 'Lee', deck: izzet }] });
    expect((await up(app, 'recordId=QRST-1-ee', 'phase\n')).status).toBe(201);
    expect((await up(app, 'recordId=QRST-1-ee&engine=antikythera', 'antikythera\n')).status).toBe(201);
    expect((await up(app, 'recordId=QRST-1-ee', 'phase again\n')).status).toBe(200);

    expect(readdirSync(dir).sort()).toEqual(['QRST-1-ee.jsonl.gz', 'antikythera@QRST-1-ee.jsonl.gz']);
    expect(await read(app, '/api/decisions/QRST-1-ee/log')).toBe('phase again\n');
    expect(await read(app, '/api/decisions/QRST-1-ee/log?engine=antikythera')).toBe('antikythera\n');

    const rows = (await (await app.request('/api/export/decisions.jsonl')).text()).trim().split('\n').map((l) => JSON.parse(l));
    const row = (engine: string) => rows.find((r) => r.engine === engine);
    expect(row('phase-rs').match.seats.map((s: any) => s.player)).toEqual(['Sam', 'Ana']);
    expect(row('antikythera').match.seats.map((s: any) => s.player)).toEqual(['Kim', 'Lee']);
    expect(await read(app, row('antikythera').log)).toBe('antikythera\n');

    // Blind review replays logs on the Phase server: it lists the Phase log with the Phase players.
    const listed = (await call(app, 'GET', '/api/review/logs')).json;
    expect(listed).toEqual([expect.objectContaining({ recordId: 'QRST-1-ee', players: ['Sam', 'Ana'] })]);
  });

  it('keeps another engine\'s log stored before logs were kept per engine when a Phase log with its id arrives', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'decisions-'));
    const store = new Store(':memory:');
    const id = createHash('sha256').update('UVWX-1-ff').digest('hex').slice(0, 32);
    store.put('decisionLogs', { id, recordId: 'UVWX-1-ff', engine: 'antikythera', bytes: 5, receivedAt: '2026-12-01T00:00:00.000Z' });
    writeFileSync(path.join(dir, 'UVWX-1-ff.jsonl.gz'), gzipSync('old\n'));
    const app = createApp({ store, cards, decisionsDir: dir });
    expect(await read(app, '/api/decisions/UVWX-1-ff/log?engine=antikythera')).toBe('old\n');
    expect((await app.request('/api/decisions/UVWX-1-ff/log')).status).toBe(404);

    expect((await up(app, 'recordId=UVWX-1-ff', 'phase\n')).status).toBe(201);
    expect(await read(app, '/api/decisions/UVWX-1-ff/log')).toBe('phase\n');
    expect(await read(app, '/api/decisions/UVWX-1-ff/log?engine=antikythera')).toBe('old\n');
    // The other engine sending its log again replaces only its own copy.
    expect((await up(app, 'recordId=UVWX-1-ff&engine=antikythera', 'new\n')).status).toBe(200);
    expect(await read(app, '/api/decisions/UVWX-1-ff/log?engine=antikythera')).toBe('new\n');
    expect(await read(app, '/api/decisions/UVWX-1-ff/log')).toBe('phase\n');
    expect(readdirSync(dir).sort()).toEqual(['UVWX-1-ff.jsonl.gz', 'antikythera@UVWX-1-ff.jsonl.gz']);
  });
});
