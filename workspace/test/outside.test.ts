import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { seedResults } from '../server/seed.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

let store: Store;
let app: ReturnType<typeof createApp>;
const call = async (method: string, p: string, body?: unknown) => {
  const res = await app.request(p, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  return { status: res.status, json: await res.json() };
};
beforeEach(async () => {
  store = new Store(':memory:');
  app = createApp({ store, cards });
  await call('POST', '/api/decks', { name: 'Izzet', text: izzet });
  await call('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', fieldShare: 0.1, text: izzet.replace('4 Opt', '4 Negate') });
  await call('POST', '/api/decks', { name: 'Boros', kind: 'gauntlet', fieldShare: 0.3, text: izzet.replace('4 Opt', '4 Shock') });
});

const range = (m: number): [number, number, number] => [m - 0.02, m, m + 0.02];
const report = (id = 'o1') => ({
  id, source: 'MTGDecks', url: 'https://mtgdecks.net/Standard/winrates', window: '60 days', fetchedAt: '2026-12-14T00:00:00Z',
  label: 'Outside data', archetypes: { Izzet: 'Izzet Spells', Golgari: 'Golgari Midrange', Boros: 'Boros Aggro' },
  cells: [{ a: 'izzet', b: 'Golgari', wins: 60, n: 100 }, { a: 'Boros', b: 'Izzet', wins: 30, n: 50 }, { a: 'Izzet', b: 'Unknown deck', wins: 1, n: 2 }],
  overall: [{ deck: 'Izzet', wins: 530, n: 1000 }],
  pick: { title: 'Pick', scenarios: [{ name: 'Today', rows: [{ deck: 'Izzet', room: range(0.52), bracket: range(0.51), day2: range(0.3), r11: range(0.08), bestShare: 0.6 }] }] },
});

describe('outside matchup data', () => {
  it('maps cells to decks by name, from both sides, and weights the field by share', async () => {
    expect((await call('POST', '/api/ingest/outside', report())).status).toBe(201);
    const m = (await call('GET', '/api/analytics/outside')).json;
    const id = (n: string) => m.columns.find((c: { name: string }) => c.name === n).id;
    const izz = m.rows.find((r: { deck: { name: string } }) => r.deck.name === 'Izzet');
    expect(izz.cells[id('Golgari')].winRate.p).toBeCloseTo(0.6);
    expect(izz.cells[id('Boros')]).toMatchObject({ wins: 20, n: 50 });
    // Field: 0.1 * 0.6 + 0.3 * 0.4 over 0.4 of share.
    expect(izz.field.winRate).toBeCloseTo(0.45);
    expect(izz.overall.n).toBe(1000);
    expect(m.study.pick.scenarios[0].rows[0].deck).toBe('Izzet');
    expect(m.study.cells).toBeUndefined();
    // Nothing became a match.
    expect((await call('GET', '/api/matches')).json).toHaveLength(0);
  });

  it('replaces a report sent again and rejects malformed ones', async () => {
    await call('POST', '/api/ingest/outside', report());
    expect((await call('POST', '/api/ingest/outside', report())).status).toBe(200);
    expect((await call('GET', '/api/analytics/outside')).json.studies).toHaveLength(1);
    const bad = { ...report('o2'), cells: [{ a: 'Izzet', b: 'Golgari', wins: 5, n: 3 }] };
    expect((await call('POST', '/api/ingest/outside', bad)).status).toBe(400);
    const badPick = { ...report('o3'), pick: { title: 'x', scenarios: [{ name: 'y', rows: [{ deck: 'Izzet', room: [0.5], bracket: range(0.5), day2: range(0.3), r11: range(0.1), bestShare: 0.5 }] }] } };
    expect((await call('POST', '/api/ingest/outside', badPick)).status).toBe(400);
  });

  it('seeds result files once each', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'results-'));
    writeFileSync(path.join(dir, 'a.json'), JSON.stringify(report()));
    expect(await seedResults(app, store, cards, dir)).toEqual(['a.json']);
    // A restart does not send it again, even after the team deletes it.
    store.delete('outsideStudies', 'o1');
    expect(await seedResults(app, store, cards, dir)).toEqual([]);
    expect((await call('GET', '/api/analytics/outside')).json.rows).toHaveLength(0);
  });
});

describe('starting results with sign-in on', () => {
  it('go in with the server token once a profile exists, and a bad file does not stop the rest', async () => {
    const s = new Store(':memory:');
    const a = createApp({ store: s, cards, teamPassword: 'team', auth: { internalToken: 'tok' } });
    const dir = mkdtempSync(path.join(tmpdir(), 'results-'));
    writeFileSync(path.join(dir, 'a.json'), JSON.stringify(report()));
    writeFileSync(path.join(dir, 'b.json'), '{ not json');
    writeFileSync(path.join(dir, 'c.json'), 'null');
    // Without the token the guard refuses.
    expect(await seedResults(a, s, cards, dir, 'wrong')).toEqual([]);
    expect(await seedResults(a, s, cards, dir, 'tok')).toEqual(['a.json']);
    expect(s.get<{ seeded: string[] }>('seeds', 'results')!.seeded).toEqual(['a.json']);
  });
});
