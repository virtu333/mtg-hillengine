import { existsSync, mkdtempSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards } from './fixtures.ts';

// Clearing launch test data: admins remove test decision logs and stale lobby games; others can't.
type App = ReturnType<typeof createApp>;
function browser(app: App) {
  let cookie = '';
  return async (method: string, url: string, body?: unknown, headers: Record<string, string> = {}) => {
    const res = await app.request(`http://ws.test${url}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
    const sc = res.headers.getSetCookie()[0];
    if (sc) cookie = sc.split(';')[0];
    const text = await res.text(); let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}

async function setup() {
  const dir = mkdtempSync(path.join(tmpdir(), 'cleanup-'));
  const store = new Store(':memory:');
  const app = createApp({ store, cards, teamPassword: 'team-secret', decisionsDir: dir });
  const dave = browser(app), sam = browser(app);
  await dave('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' }); // first profile: admin
  await sam('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
  return { app, store, dir, dave, sam };
}

describe('admin cleanup of test data', () => {
  it('deletes a decision log so it leaves the decision picker', async () => {
    const { app, dir, dave, sam } = await setup();
    const up = await app.request('http://ws.test/api/ingest/decisions?recordId=OWS0GL-1-ab', { method: 'POST', headers: { host: 'ws.test', authorization: 'Bearer team-secret', 'content-type': 'application/gzip' }, body: new Uint8Array(gzipSync('{"t":"start"}\n')) });
    expect(up.status).toBe(201);
    expect((await dave('GET', '/api/review/logs')).json.map((l: any) => l.recordId)).toEqual(['OWS0GL-1-ab']);

    expect((await sam('DELETE', '/api/admin/decisions/OWS0GL-1-ab')).status).toBe(403);
    expect((await dave('DELETE', '/api/admin/decisions/OWS0GL-1-ab')).status).toBe(200);
    expect((await dave('GET', '/api/review/logs')).json).toEqual([]);
    expect(readdirSync(dir).filter((f) => f.endsWith('.gz'))).toEqual([]);
    expect((await dave('DELETE', '/api/admin/decisions/OWS0GL-1-ab')).status).toBe(404);
    expect((await dave('DELETE', '/api/admin/decisions/..%2Fx')).status).toBe(404);
    expect(existsSync(dir)).toBe(true);
  });

  it('closes a stale started game so it leaves its players’ Rejoin strip', async () => {
    const { store, dave, sam } = await setup();
    const at = new Date().toISOString();
    const base = { versionId: 'v', format: 'standard', match: 'bo3', assist: 'practice', lists: 'open', mode: 'counted', createdAt: at };
    store.put('openGames', { ...base, id: 'stale', host: 'Sam', joiner: 'Dave', code: 'AAAA', status: 'started', startedAt: at });
    store.put('openGames', { ...base, id: 'filed', host: 'Sam', joiner: 'Dave', code: 'BBBB', status: 'started', startedAt: at, filedAt: at });
    expect((await sam('GET', '/api/lobby/in-progress')).json.map((g: any) => g.id)).toEqual(['stale']);

    // Only admins list every game; a non-host non-admin can't close one, and the host can't close a started one.
    expect((await sam('GET', '/api/admin/open-games')).status).toBe(403);
    expect((await dave('GET', '/api/admin/open-games')).json.map((g: any) => [g.id, g.status])).toEqual([['stale', 'started'], ['filed', 'started']]);
    await sam('DELETE', '/api/lobby/stale');
    expect((await sam('GET', '/api/lobby/in-progress')).json).toHaveLength(1);

    expect((await dave('DELETE', '/api/lobby/stale')).status).toBe(200);
    expect((await sam('GET', '/api/lobby/in-progress')).json).toEqual([]);
    expect(store.get<any>('openGames', 'stale').status).toBe('closed');
    // A game that filed its result keeps its record as it was.
    await dave('DELETE', '/api/lobby/filed');
    expect(store.get<any>('openGames', 'filed').status).toBe('started');
  });

  it('lets an admin delete anyone’s saved hand, and nobody else', async () => {
    const { store, dave, sam } = await setup();
    store.put('hands', { id: 'h1', player: 'review-1', versionId: 'v', opponent: 'unknown', side: 'play', game: 1, mulligans: 0, seen: [], kept: true, bottom: [], source: 'dealt', createdAt: new Date().toISOString() });
    expect((await sam('DELETE', '/api/hands/h1')).status).toBe(403);
    expect((await dave('DELETE', '/api/hands/h1')).status).toBe(200);
    expect(store.get('hands', 'h1')).toBeUndefined();
  });
});
