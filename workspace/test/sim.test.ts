import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
const call = async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() };
};
beforeEach(() => { app = createApp({ store: new Store(':memory:'), cards }); });

const other = izzet.replace('4 Play with Fire', '4 Negate');
const rec = (w: number, l: number, d = 0) => ({ w, l, d });
const side = (name: string, list: string, pilot = 'pilot') => ({ name, hash: name, pilot, list, unverified: [{ name: 'Opt', status: 'unchecked' }] });
const report = (id = 's1') => ({
  tool: { name: 'hillsim', version: '0.1.0' },
  engine: { name: 'antikythera', version: 'ee7b1e9a0' },
  label: 'exploratory simulation',
  studies: [{
    id, a: side('izzet', izzet), b: side('other', other), base_seed: 1, pairs: 50, unit: 'game1',
    games: rec(60, 38, 2), win_rate: { p: 0.61, lo: 0.52, hi: 0.70 }, unresolved_range: [0.6, 0.62],
    on_play: rec(35, 15), on_draw: rec(25, 23, 2), game1: rec(60, 38, 2), post_board: null, matches: null,
    unresolved: { unfinished: 0, engine_errors: 0, samples: [] }, mean_turns: 9.5, label: 'exploratory simulation',
    caveats: [], digest: 'abc', replay_check: 'ok',
  }],
  controls: [{ deck: 'izzet', hash: 'izzet', pilot: 'pilot', games: 100, seat0: rec(50, 50), seat0_rate: { p: 0.5, lo: 0.4, hi: 0.6 }, pass: true }],
});

describe('simulated results', () => {
  it('are stored apart from matches and shown from both sides', async () => {
    const r = await call('POST', '/api/ingest/sim', report());
    expect(r.status).toBe(201);
    expect(r.json.studies[0].created).toBe(true);
    // No human matches were created.
    expect((await call('GET', '/api/analytics/matrix?modes=controlled,rehearsal,exploration')).json.excludedMatches).toBe(0);
    const m = (await call('GET', '/api/analytics/sim-matrix')).json;
    expect(m.rows).toHaveLength(2);
    const [x, y] = m.rows;
    const cxy = x.cells[y.deck.id], cyx = y.cells[x.deck.id];
    expect(cxy.games.w + cyx.games.w).toBe(98);
    const a = x.deck.name.startsWith('izzet') ? cxy : cyx;
    const b = a === cxy ? cyx : cxy;
    expect(a.games).toEqual(rec(60, 38, 2));
    expect(b.games).toEqual(rec(38, 60, 2));
    expect(b.onPlay).toEqual(rec(23, 25, 2));
    expect(b.winRate.p).toBeCloseTo(0.39);
    expect(b.winRate.lo).toBeCloseTo(0.30);
    expect(a.controls).toEqual({ me: true, opp: undefined });
    expect(a.unverified).toBe(1);
  });

  it('updates a study sent twice and reuses deck versions', async () => {
    await call('POST', '/api/ingest/sim', report());
    const first = (await call('GET', '/api/analytics/sim-matrix')).json.rows[0];
    const again = await call('POST', '/api/ingest/sim', report());
    expect(again.status).toBe(200);
    expect(again.json.studies[0].created).toBe(false);
    const after = (await call('GET', '/api/analytics/sim-matrix')).json.rows[0];
    const when = (row: any) => (Object.values(row.cells)[0] as any).study.receivedAt;
    expect(when(after)).toBe(when(first));
    await call('POST', '/api/ingest/sim', report('s2'));
    const decks = (await call('GET', '/api/decks')).json;
    expect(decks).toHaveLength(2);
  });

  it('keeps pilot setups in separate grids', async () => {
    await call('POST', '/api/ingest/sim', report());
    const greedy = report('s3');
    greedy.studies[0].a.pilot = 'greedy'; greedy.studies[0].b.pilot = 'greedy';
    greedy.studies[0].games = rec(10, 90);
    await call('POST', '/api/ingest/sim', greedy);
    const m = (await call('GET', `/api/analytics/sim-matrix?pilot=${encodeURIComponent('greedy, game 1')}`)).json;
    expect(m.pilots.sort()).toEqual(['greedy, game 1', 'pilot, game 1']);
    expect(m.pilot).toBe('greedy, game 1');
    const cells = m.rows.flatMap((r: any) => Object.values(r.cells)) as any[];
    expect(cells.every((c) => c.pilot === 'greedy')).toBe(true);
  });

  it('shows best-of-three studies with match points from both sides', async () => {
    const r: any = { ...report('bo3'), board: 'guides' };
    Object.assign(r.studies[0], { unit: 'bo3', matches: rec(30, 18, 2), post_board: rec(20, 30), match_points: 1.84 });
    await call('POST', '/api/ingest/sim', r);
    await call('POST', '/api/ingest/sim', report('g1'));
    const m = (await call('GET', '/api/analytics/sim-matrix?pilot=pilot')).json;
    expect(m.pilots.sort()).toEqual(['pilot', 'pilot, game 1']);
    const cells = m.rows.flatMap((row: any) => Object.values(row.cells)) as any[];
    const a = cells.find((c) => !c.flipped), b = cells.find((c) => c.flipped);
    expect(a.matchPoints).toBeCloseTo(1.84);
    expect(b.matches).toEqual(rec(18, 30, 2));
    expect(b.matchPoints).toBeCloseTo((3 * 18 + 2) / 50);
    expect(b.postBoard).toEqual(rec(30, 20));
  });

  it('rejects malformed reports', async () => {
    const noHash = report();
    (noHash.studies[0].a as any).hash = undefined;
    expect((await call('POST', '/api/ingest/sim', noHash)).status).toBe(400);
    const badRange = report();
    (badRange.studies[0] as any).unresolved_range = 'x';
    expect((await call('POST', '/api/ingest/sim', badRange)).status).toBe(400);
    const r = await call('POST', '/api/ingest/sim', { engine: { name: 'x', version: '1' }, studies: [{ id: 's' }] });
    expect(r.status).toBe(400);
    expect(r.json.problems.length).toBeGreaterThan(0);
  });
});
