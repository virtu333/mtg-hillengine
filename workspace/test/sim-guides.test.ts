import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { pilotKey } from '../shared/sim.ts';
import { cards, izzet } from './fixtures.ts';

// Sideboarding in simulated matches: the guide export hillsim reads, and how sideboarded results are shown.
let app: ReturnType<typeof createApp>;
// Set-up goes through the admin token; the scripts' own calls (sim:guides, sim:push) use the team password.
const admin = { authorization: 'Bearer admin-secret' };
const team = { authorization: 'Bearer team-secret' };
const call = async (method: string, path: string, body?: unknown, auth = admin) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...auth }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const otherList = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');

beforeEach(() => {
  app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret', auth: { adminToken: 'admin-secret' } });
});

describe('guides for the simulator', () => {
  it('exports every version, with its newest frozen guide only', async () => {
    const d = (await call('POST', '/api/decks', { name: 'Izzet Prowess', format: 'standard', text: izzet, kind: 'ours' })).json;
    await call('POST', '/api/decks', { name: 'Izzet Control', format: 'standard', text: otherList, kind: 'gauntlet' });
    const branches = [
      { id: 'u', opponent: 'unknown', side: 'either', ins: [], outs: [] },
      { id: 'c', opponent: 'Izzet Control', side: 'draw', ins: [{ name: 'Negate', qty: 2 }], outs: [{ name: 'Play with Fire', qty: 2 }] },
    ];
    const g = (await call('POST', '/api/guides', { deckVersionId: d.version.id, branches })).json;
    let out = (await call('GET', '/api/sim/guides')).json;
    expect(out.schema).toBe(1);
    expect(out.decks.map((x: any) => x.deck)).toEqual(['Izzet Prowess', 'Izzet Control']);
    // Not frozen yet: no guide.
    expect(out.decks[0].guide).toBeNull();
    expect((await call('PATCH', `/api/guides/${g.id}`, { frozen: true })).status).toBe(200);
    out = (await call('GET', '/api/sim/guides')).json;
    expect(out.decks[0].guide.id).toBe(g.id);
    expect((await call('GET', '/api/sim/guides', undefined, team)).json.decks).toEqual(out.decks);
    expect(out.decks[0].guide.branches[1].opponent).toBe('Izzet Control');
    expect(out.decks[0].main.find((e: any) => e.name === 'Opt').qty).toBe(4);
    expect(out.decks[0].side.length).toBeGreaterThan(0);
    expect((await call('GET', '/api/sim/guides?format=modern')).json.decks).toEqual([]);
  });

  it('keeps sideboarded and unsideboarded results in separate grids and says how each side boarded', async () => {
    const side = (list: string, name: string, summary?: string) => ({ name, hash: name, pilot: 'pilot', list, unverified: [], ...(summary ? { board: { source: 'default', summary, games_play: 3, games_draw: 4 } } : {}) });
    const study = (id: string, summaries: [string?, string?]) => ({
      id, a: side(izzet, 'A', summaries[0]), b: side(otherList, 'B', summaries[1]), base_seed: 1, pairs: 10, unit: 'bo3', games: { w: 6, l: 4, d: 0 }, win_rate: { p: 0.6, lo: 0.3, hi: 0.8 },
      unresolved_range: [0.6, 0.6], on_play: { w: 3, l: 2, d: 0 }, on_draw: { w: 3, l: 2, d: 0 }, game1: { w: 6, l: 4, d: 0 }, post_board: null, matches: null,
      unresolved: { unfinished: 0, engine_errors: 0, samples: [] }, mean_turns: 8, label: 'x', caveats: [], digest: 'd', replay_check: 'ok',
    });
    const rep = (board: string | undefined, s: ReturnType<typeof study>) => ({ tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, ...(board ? { board } : {}), studies: [s], controls: [] });
    expect((await call('POST', '/api/ingest/sim', rep(undefined, study('old', [])), team)).status).toBe(201);
    expect((await call('POST', '/api/ingest/sim', rep('guides', study('new', ['default plan: 2 in on the play, 2 on the draw', 'no sideboarding'])))).status).toBe(201);
    expect((await call('POST', '/api/ingest/sim', rep('sometimes', study('bad', [])))).status).toBe(400);
    const m = (await call('GET', '/api/analytics/sim-matrix')).json;
    expect(m.pilots.sort()).toEqual(['pilot', 'pilot, no sideboarding']);
    const grid = (await call('GET', '/api/analytics/sim-matrix?pilot=pilot')).json;
    const row = grid.rows.find((r: any) => r.deck.name.startsWith('B'));
    const cell: any = Object.values(row.cells)[0];
    // Seen from B's side: B is "me".
    expect(cell.board).toEqual({ me: 'no sideboarding', opp: 'default plan: 2 in on the play, 2 on the draw' });
    expect(pilotKey({ aPilot: 'pilot', bPilot: 'pilot', unit: 'game1' })).toBe('pilot, game 1');
  });
});
