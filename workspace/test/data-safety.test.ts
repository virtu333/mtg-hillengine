import { existsSync, mkdtempSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { backupNow } from '../server/backups.ts';
import { CardIndex } from '../shared/cards.ts';
import { cards, izzet } from './fixtures.ts';

type App = ReturnType<typeof createApp>;
const call = async (app: App, method: string, url: string, body?: unknown) => {
  const res = await app.request(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const record = (recordId: string, engine = 'phase-rs') => ({ engine: { name: engine, version: '1' }, recordId, complete: true, seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 1 }] });

describe('deck names', () => {
  it('allows one deck per name in a format, on create and on rename', async () => {
    const app = createApp({ store: new Store(':memory:'), cards });
    const a = await call(app, 'POST', '/api/decks', { name: 'Izzet Prowess', text: izzet });
    expect(a.status).toBe(201);
    const dup = await call(app, 'POST', '/api/decks', { name: '  izzet prowess ', text: izzet });
    expect(dup.status).toBe(409);
    expect(dup.json.error).toBe('There is already a Standard deck named "Izzet Prowess".');
    // Another format keeps its own names.
    expect((await call(app, 'POST', '/api/decks', { name: 'Izzet Prowess', format: 'modern', text: izzet })).status).toBe(201);

    const b = await call(app, 'POST', '/api/decks', { name: 'Izzet Tempo', text: izzet });
    expect((await call(app, 'PATCH', `/api/decks/${b.json.deck.id}`, { name: 'IZZET PROWESS' })).status).toBe(409);
    // Renaming a deck to its own name in another case is fine.
    expect((await call(app, 'PATCH', `/api/decks/${a.json.deck.id}`, { name: 'Izzet prowess' })).status).toBe(200);
    // An archived deck still holds its name.
    await call(app, 'PATCH', `/api/decks/${a.json.deck.id}`, { archived: true });
    expect((await call(app, 'POST', '/api/decks', { name: 'Izzet Prowess', text: izzet })).json.error).toMatch(/\(archived\)/);
    expect((await call(app, 'GET', '/api/decks')).json.filter((d: any) => d.format === 'standard')).toHaveLength(2);
  });
});

describe('ingest before the card database is loaded', () => {
  it('refuses engine and simulator records with 503, so the sender retries instead of making duplicate decks', async () => {
    const empty = new CardIndex({ updatedAt: '', cards: [] });
    const app = createApp({ store: new Store(':memory:'), cards: empty });
    const r = await call(app, 'POST', '/api/ingest/match', record('R-1'));
    expect(r.status).toBe(503);
    const side = (name: string) => ({ name, hash: name, pilot: 'pilot', list: izzet, unverified: [] });
    const study = {
      id: 's1', a: side('A'), b: side('B'), base_seed: 1, pairs: 10, unit: 'game1', games: { w: 6, l: 4, d: 0 }, win_rate: { p: 0.6, lo: 0.3, hi: 0.8 },
      unresolved_range: [0.6, 0.6], on_play: { w: 3, l: 2, d: 0 }, on_draw: { w: 3, l: 2, d: 0 }, game1: { w: 6, l: 4, d: 0 }, post_board: null, matches: null,
      unresolved: { unfinished: 0, engine_errors: 0, samples: [] }, mean_turns: 8, label: 'x', caveats: [], digest: 'd', replay_check: 'ok',
    };
    expect((await call(app, 'POST', '/api/ingest/sim', { tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, studies: [study], controls: [] })).status).toBe(503);
    expect((await call(app, 'GET', '/api/decks')).json).toEqual([]);
    expect((await call(app, 'GET', '/api/matches')).json).toEqual([]);
  });
});

describe('decision logs', () => {
  it('writes logs without leaving temp files and joins them to the match of their engine', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'decisions-'));
    const app = createApp({ store: new Store(':memory:'), cards, decisionsDir: dir });
    const up = (q: string) => app.request(`/api/ingest/decisions?${q}`, { method: 'POST', body: new Uint8Array(gzipSync('{"t":"start"}\n')) });
    expect((await up('recordId=P-1')).status).toBe(201);
    expect((await up('recordId=A-1&engine=antikythera')).status).toBe(201);
    expect((await up('recordId=A-2&engine=bad/name')).status).toBe(400);
    expect(readdirSync(dir).sort()).toEqual(['P-1.jsonl.gz', 'antikythera@A-1.jsonl.gz']);
    await call(app, 'POST', '/api/ingest/match', record('P-1'));
    await call(app, 'POST', '/api/ingest/match', record('A-1', 'antikythera'));
    const rows = (await (await app.request('/api/export/decisions.jsonl')).text()).trim().split('\n').map((l) => JSON.parse(l));
    expect(rows.map((r) => [r.recordId, r.engine, !!r.match])).toEqual([['P-1', 'phase-rs', true], ['A-1', 'antikythera', true]]);
  });
});

describe('database safety', () => {
  it('waits for other writers instead of failing at once', () => {
    const store = new Store(':memory:');
    const db = (store as unknown as { db: DatabaseSync }).db;
    expect(db.prepare('PRAGMA busy_timeout').get()).toEqual({ timeout: 5000 });
  });

  it('keeps the newest backups and only complete files', () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'ws-backup-'));
    const store = new Store(path.join(dir, 'workspace.sqlite'));
    store.put('decks', { id: 'd1', name: 'Izzet' });
    const out = path.join(dir, 'backups');
    writeFileSync(path.join(dir, 'placeholder'), '');
    for (let i = 0; i < 4; i++) backupNow(store, out, 2, new Date(Date.UTC(2026, 11, 1 + i)));
    // A copy cut off by a restart is cleared the next time.
    writeFileSync(path.join(out, 'workspace-2026-12-09T00-00-00Z.sqlite.tmp'), 'partial');
    const last = backupNow(store, out, 2, new Date(Date.UTC(2026, 11, 10)));
    expect(readdirSync(out).sort()).toEqual(['workspace-2026-12-04T00-00-00Z.sqlite', 'workspace-2026-12-10T00-00-00Z.sqlite']);
    const copy = new Store(last);
    expect(copy.get('decks', 'd1')).toEqual({ id: 'd1', name: 'Izzet' });
  });

  it('lets admins download a copy of the database', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'ws-dl-'));
    const store = new Store(path.join(dir, 'workspace.sqlite'));
    const app = createApp({ store, cards, teamPassword: 'team', auth: { adminToken: 'admin' } });
    store.put('decks', { id: 'd1', name: 'Izzet' });
    expect((await app.request('/api/admin/backup', { headers: { authorization: 'Bearer team' } })).status).toBe(403);
    const res = await app.request('/api/admin/backup', { headers: { authorization: 'Bearer admin' } });
    expect(res.status).toBe(200);
    expect(res.headers.get('content-disposition')).toMatch(/^attachment; filename="workspace-.*\.sqlite"$/);
    const file = path.join(dir, 'download.sqlite');
    writeFileSync(file, Buffer.from(await res.arrayBuffer()));
    expect(new Store(file).get('decks', 'd1')).toEqual({ id: 'd1', name: 'Izzet' });
    expect(existsSync(file)).toBe(true);
  });
});
