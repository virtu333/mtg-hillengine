import { readFileSync, writeFileSync } from 'node:fs';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cardKey } from '../shared/cards.ts';
import { cards, izzet } from './fixtures.ts';

// The seams with the simulator, pinned by files in fixtures/seam/ that sim/ tests read too:
// the guide export hillsim reads (guides.json), the report it sends back (report.json), and how
// each side compares card names (card-names.tsv). A change on either side fails a test until the
// fixture is regenerated: UPDATE_SEAM=1 npm test -- seam (workspace), UPDATE_SEAM=1 cargo test seam (sim).
const SEAM = new URL('../../fixtures/seam/', import.meta.url);
const update = !!process.env.UPDATE_SEAM;

let app: ReturnType<typeof createApp>;
// Set-up goes through the admin token; the scripts' own calls (sim:guides, sim:push) use the team password.
const admin = { authorization: 'Bearer admin-secret' };
const team = { authorization: 'Bearer team-secret' };
const call = async (method: string, path: string, body?: unknown, auth = admin) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...auth }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() };
};
beforeEach(() => { app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret', auth: { adminToken: 'admin-secret' } }); });

const control = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');

describe('seam with the simulator', () => {
  it('exports guides in the shape fixtures/seam/guides.json pins', async () => {
    const made = await call('POST', '/api/decks', { name: 'Izzet Prowess', format: 'standard', text: izzet, kind: 'ours' });
    expect(made.status, JSON.stringify(made.json)).toBe(201);
    const d = made.json;
    await call('POST', '/api/decks', { name: 'Izzet Control', format: 'standard', text: control, kind: 'gauntlet' });
    const branches = [
      { id: 'u', opponent: 'unknown', side: 'either', ins: [{ name: 'Negate', qty: 1 }], outs: [{ name: 'Play with Fire', qty: 1 }] },
      { id: 'p', opponent: 'Izzet Control', side: 'play', ins: [{ name: 'Negate', qty: 2 }], outs: [{ name: 'Play with Fire', qty: 2 }], note: 'They have few creatures.' },
      { id: 'd', opponent: 'Izzet Control', side: 'draw', ins: [{ name: 'Negate', qty: 3 }], outs: [{ name: 'Play with Fire', qty: 3 }] },
      { id: 'c', opponent: 'Izzet Control', side: 'either', condition: 'saw Abrade', ins: [{ name: 'Abrade', qty: 2 }], outs: [{ name: 'Opt', qty: 2 }] },
    ];
    const g = (await call('POST', '/api/guides', { deckVersionId: d.version.id, branches })).json;
    expect((await call('PATCH', `/api/guides/${g.id}`, { frozen: true })).status).toBe(200);
    const out = (await call('GET', '/api/sim/guides', undefined, team)).json;
    // Ids and times differ on every run; the fixture holds placeholders.
    const ids = new Map<string, string>();
    const id = (x: string) => ids.get(x) ?? (ids.set(x, `id-${ids.size + 1}`), ids.get(x)!);
    const fixed = {
      ...out, exported_at: '2026-12-15T00:00:00.000Z',
      decks: out.decks.map((x: any) => ({ ...x, version_id: id(x.version_id), guide: x.guide && { ...x.guide, id: id(x.guide.id), updated_at: '2026-12-15T00:00:00.000Z' } })),
    };
    const file = new URL('guides.json', SEAM);
    if (update) writeFileSync(file, JSON.stringify(fixed, null, 2) + '\n');
    expect(fixed).toEqual(JSON.parse(readFileSync(file, 'utf8')));
  });

  it('takes the report in fixtures/seam/report.json and shows its sideboard notes', async () => {
    const rep = JSON.parse(readFileSync(new URL('report.json', SEAM), 'utf8'));
    const r = await call('POST', '/api/ingest/sim', rep, team);
    expect(r.status, JSON.stringify(r.json)).toBe(201);
    const noted = rep.studies.flatMap((s: any) => [s.a.board?.note, s.b.board?.note]).filter(Boolean);
    expect(noted.length, 'the fixture has a plan with a note').toBeGreaterThan(0);
    const m = (await call('GET', '/api/analytics/sim-matrix')).json;
    const shown = m.rows.flatMap((row: any) => Object.values(row.cells).map((c: any) => c.boardNotes.me)).filter(Boolean);
    expect(new Set(shown)).toEqual(new Set(noted));
  });

  it('compares card names as fixtures/seam/card-names.tsv says', () => {
    const rows = readFileSync(new URL('card-names.tsv', SEAM), 'utf8').split('\n').filter((l) => l && !l.startsWith('#')).map((l) => l.split('\t'));
    const col = rows[0].indexOf('workspace');
    const got = rows.slice(1).map((r) => `${r[0]} | ${r[1]}: ${cardKey(r[0]) === cardKey(r[1]) ? 'same' : 'different'}`);
    expect(got).toEqual(rows.slice(1).map((r) => `${r[0]} | ${r[1]}: ${r[col]}`));
  });
});
