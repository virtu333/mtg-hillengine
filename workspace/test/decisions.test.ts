import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
const json = async (method: string, url: string, body?: unknown) => {
  const res = await app.request(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() };
};
const upload = (recordId: string, body: Uint8Array<ArrayBuffer> | Buffer) =>
  app.request(`/api/ingest/decisions?recordId=${encodeURIComponent(recordId)}`, { method: 'POST', headers: { 'content-type': 'application/gzip' }, body: new Uint8Array(body) });

beforeEach(() => {
  const dir = mkdtempSync(path.join(tmpdir(), 'decisions-'));
  app = createApp({ store: new Store(':memory:'), cards, decisionsDir: dir });
});

describe('decision logs', () => {
  it('stores a gzipped log, serves it back, and pairs it with the match and its notes', async () => {
    const log = gzipSync('{"t":"start","v":1}\n{"t":"act","actor":0}\n');
    // The log may arrive before the match record.
    expect((await upload('ABCD-1-ff', log)).status).toBe(201);
    expect((await upload('ABCD-1-ff', log)).status).toBe(200);

    const rec = { engine: { name: 'phase-rs', version: '0.1' }, recordId: 'ABCD-1-ff', complete: true, seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 1 }, { onPlay: 1, winner: 0 }, { onPlay: 0, winner: 1 }] };
    const { json: ingested } = await json('POST', '/api/ingest/match', rec);
    const m = (await json('GET', `/api/matches?sessionId=${ingested.sessionId}`)).json[0];
    m.games[0].lossReason = 'Mana utilization';
    m.games[0].note = 'Kept a one-lander on the play';
    await json('PATCH', `/api/matches/${m.id}`, { games: m.games });

    const res = await app.request('/api/export/decisions.jsonl');
    const rows = (await res.text()).trim().split('\n').map((l) => JSON.parse(l));
    expect(rows).toHaveLength(1);
    expect(rows[0].recordId).toBe('ABCD-1-ff');
    expect(rows[0].match.seats.map((s: any) => s.player)).toEqual(['Sam', 'Ana']);
    expect(rows[0].match.games[0]).toMatchObject({ winner: 1, onPlay: 0, lossReason: 'Mana utilization', note: 'Kept a one-lander on the play' });

    const file = await app.request(rows[0].log);
    expect(file.status).toBe(200);
    expect(Buffer.from(await file.arrayBuffer())).toEqual(log);
  });
  it('refuses uncompressed logs and missing record ids', async () => {
    expect((await upload('x', new TextEncoder().encode('{"t":"start"}'))).status).toBe(400);
    expect((await upload('', gzipSync('x'))).status).toBe(400);
    expect((await upload('../etc', gzipSync('x'))).status).toBe(400);
    expect((await upload('A/B', gzipSync('x'))).status).toBe(400);
    expect((await app.request('/api/decisions/nope/log')).status).toBe(404);
  });
});
