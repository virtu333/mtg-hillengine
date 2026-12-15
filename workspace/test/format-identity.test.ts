import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';
import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { applyFormatBackfill, planFormatBackfill, reconcileStandard } from '../server/formats.ts';

// Every match carries one format, from the Play link through ingest to the matchup grid.
// The first seven checks are an outside reviewer's (2026-12-14), run against two decks with
// the same name in Standard and Modern.

let app: ReturnType<typeof createApp>;
let store: Store;
let cookie = '';
const call = async (method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc) cookie = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const team = { authorization: 'Bearer team-secret' };
/** Legal in Modern only: Fire // Ice is not Standard-legal in the fixtures. */
const modernList = izzet.replace('4 Opt', '4 Fire // Ice');
const otherList = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');

const record = (over: Record<string, unknown> = {}) => ({
  engine: { name: 'phase-rs', version: '0.145.0' }, recordId: `r-${Math.random().toString(36).slice(2)}`, complete: true,
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: otherList }],
  games: [{ number: 1, onPlay: 0, winner: 0 }, { number: 2, onPlay: 1, winner: 0 }],
  ...over,
});

beforeEach(async () => {
  cookie = '';
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret', auth: { gameUrl: 'https://game.test' } });
  expect((await call('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
});

const deck = async (name: string, format: string, text: string, kind = 'ours') => (await call('POST', '/api/decks', { name, format, text, kind })).json;
const session = async (mode = 'counted') => (await call('POST', '/api/sessions', { title: 'S', mode })).json;

describe('format identity: the outside reviewer\'s checks', () => {
  it('1. same-name decks in two formats never share a game link', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const a = await call('POST', '/api/play', { versionId: std.version.id });
    const b = await call('POST', '/api/play', { versionId: mod.version.id });
    expect(a.status).toBe(200);
    expect(new URL(a.json.url).searchParams.get('format')).toBe('Standard');
    // The game client plays Standard only, so a Modern pick is refused instead of opening the Standard deck.
    expect(b.status).toBe(400);
    expect(b.json.url).toBeUndefined();
    expect(store.all<any>('playIntents').map((i) => i.versionId)).toEqual([std.version.id]);
  });

  it('1a. Play goes to the start page; a bot game leaves no intent to file by', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const bot = await call('POST', '/api/play', { versionId: std.version.id, opponent: 'bot', match: 'bo1' });
    const url = new URL(bot.json.url);
    expect(url.pathname).toBe('/start');
    expect(url.searchParams.get('vs')).toBe('bot');
    expect(url.searchParams.get('match')).toBe('bo1');
    expect(bot.json.recorded).toBe(false);
    expect(store.all<any>('playIntents')).toHaveLength(0);
    const mate = await call('POST', '/api/play', { versionId: std.version.id });
    expect(new URL(mate.json.url).searchParams.get('vs')).toBe('teammate');
    expect(new URL(mate.json.url).searchParams.get('match')).toBe('bo3');
    expect(store.all<any>('playIntents')).toHaveLength(1);
  });

  it('1b. an archived deck is refused as archived', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    await call('PATCH', `/api/decks/${std.deck.id}`, { archived: true });
    const r = await call('POST', '/api/play', { versionId: std.version.id });
    expect(r.status).toBe(400);
    expect(r.json.error).toBe('Izzet Prowess is archived.');
  });

  it('2. Log match finds the opponent by name in our deck\'s format', async () => {
    await deck('Energy', 'standard', otherList, 'gauntlet');
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const s = await session();
    const m = await call('POST', '/api/matches', { sessionId: s.id, aVersionId: mod.version.id, bDeck: 'Energy', games: [{ aOnPlay: true, winner: 'a' }] });
    expect(m.status).toBe(201);
    expect(m.json.format).toBe('modern');
    const opp = store.get<any>('decks', m.json.bDeckId);
    expect(opp).toMatchObject({ name: 'Energy', format: 'modern', kind: 'gauntlet' });
    // A second Modern log reuses that Modern deck.
    const m2 = await call('POST', '/api/matches', { sessionId: s.id, aVersionId: mod.version.id, bDeck: 'energy', games: [{ aOnPlay: true, winner: 'b' }] });
    expect(m2.json.bDeckId).toBe(m.json.bDeckId);
  });

  it('3. a match between decks of two formats is refused', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const stdOpp = await deck('Golgari', 'standard', otherList, 'gauntlet');
    const modOpp = await deck('Energy', 'modern', modernList, 'gauntlet');
    const s = await session();
    const games = [{ aOnPlay: true, winner: 'a' }];
    expect((await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bDeckId: modOpp.deck.id, games })).status).toBe(400);
    expect((await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bVersionId: modOpp.version.id, games })).status).toBe(400);
    const ok = await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bDeckId: stdOpp.deck.id, games });
    expect(ok.status).toBe(201);
    // Editing it into a cross-format match is refused too, and changes nothing.
    expect((await call('PATCH', `/api/matches/${ok.json.id}`, { bDeckId: modOpp.deck.id })).status).toBe(400);
    expect((await call('PATCH', `/api/matches/${ok.json.id}`, { bVersionId: modOpp.version.id })).status).toBe(400);
    expect(store.get<any>('matches', ok.json.id)).toMatchObject({ bDeckId: stdOpp.deck.id, format: 'standard' });
    // Engine records too: a seat launched with a Modern version can't be in a Standard match.
    const rec = record({ format: 'standard', seats: [{ player: 'Sam', deck: izzet, deckVersionId: std.version.id }, { player: 'Ana', deck: modernList, deckVersionId: modOpp.version.id }] });
    expect((await call('POST', '/api/ingest/match', rec, team)).status).toBe(400);
    expect(store.all<any>('matches')).toHaveLength(1);
  });

  it('4. each format has its own matchup grid', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    await deck('Golgari', 'standard', otherList, 'gauntlet');
    const s = await session();
    const games = [{ aOnPlay: true, winner: 'a' }];
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bDeck: 'Golgari', games });
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: mod.version.id, bDeck: 'Energy', games });
    // A Modern ladder result goes to a Modern ladder session and the Modern grid only.
    const ladder = await call('POST', '/api/matches', { ladder: true, date: '2026-12-14', aVersionId: mod.version.id, bDeck: 'Golgari', games });
    expect(ladder.status).toBe(201);
    expect(store.get<any>('sessions', ladder.json.sessionId)).toMatchObject({ mode: 'ladder', format: 'modern' });
    expect(store.get<any>('decks', ladder.json.bDeckId).format).toBe('modern');
    const modernLadder = (await call('GET', '/api/analytics/matrix?modes=ladder&format=modern')).json;
    expect(modernLadder.rows.map((r: any) => r.deck.id)).toEqual([mod.deck.id]);
    expect(modernLadder.columns.map((c: any) => [c.name, c.format])).toEqual([['Golgari', 'modern']]);
    expect((await call('GET', '/api/analytics/matrix?modes=ladder')).json.columns).toEqual([]);
    const modern = (await call('GET', '/api/analytics/matrix?modes=counted&format=modern')).json;
    expect(modern.format).toBe('modern');
    expect(modern.rows.map((r: any) => r.deck.id)).toEqual([mod.deck.id]);
    expect(modern.columns.map((c: any) => c.name)).toEqual(['Energy']);
    const standard = (await call('GET', '/api/analytics/matrix?modes=counted')).json;
    expect(standard.format).toBe('standard');
    expect(standard.rows.map((r: any) => r.deck.id)).toEqual([std.deck.id]);
    expect(standard.columns.map((c: any) => c.name)).toEqual(['Golgari']);
    expect((await call('GET', '/api/analytics/matrix?format=vintage')).status).toBe(400);
  });

  it('5. an identical list registered in two formats is filed by the record\'s format', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    await deck('Golgari', 'standard', otherList, 'gauntlet');
    // Registered later, so a format-blind lookup would pick these.
    await deck('Izzet Prowess', 'modern', izzet);
    await deck('Golgari', 'modern', otherList, 'gauntlet');
    const r = await call('POST', '/api/ingest/match', record({ format: 'standard' }), team);
    expect(r.status).toBe(201);
    const m = store.get<any>('matches', r.json.matchId);
    expect(m.format).toBe('standard');
    expect(m.aVersionId).toBe(std.version.id);
    expect(store.get<any>('decks', m.bDeckId).format).toBe('standard');
  });

  it('6. an unknown list from a Modern game becomes a Modern gauntlet deck', async () => {
    const r = await call('POST', '/api/ingest/match', record({ format: 'modern', seats: [{ player: 'Sam', deck: modernList }, { player: 'Ana', deck: otherList }] }), team);
    expect(r.status).toBe(201);
    const m = store.get<any>('matches', r.json.matchId);
    expect(m.format).toBe('modern');
    for (const vid of [m.aVersionId, m.bVersionId]) {
      const d = store.get<any>('decks', store.get<any>('versions', vid).deckId);
      expect(d).toMatchObject({ format: 'modern', kind: 'gauntlet' });
    }
  });

  it('7. a Play pick only files a match of the same format', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    await deck('Izzet Prowess', 'modern', izzet);
    await deck('Golgari', 'modern', otherList, 'gauntlet');
    // Sam hosts a counted game with the Standard list, then the same 75 is played in it as a Modern game.
    const h = await call('POST', '/api/play', { versionId: std.version.id, opponent: 'teammate', host: true, mode: 'counted' });
    expect(h.status).toBe(200);
    const code = new URL(h.json.url).searchParams.get('code')!;
    const r = await call('POST', '/api/ingest/match', record({ recordId: `${code}-1-ab`, format: 'modern', startedAt: new Date().toISOString() }), team);
    const m = store.get<any>('matches', r.json.matchId);
    expect(m.format).toBe('modern');
    expect(m.tags).toContain('not-the-picked-list');
    expect(store.get<any>('sessions', m.sessionId).mode).toBe('exploration');
  });
});

describe('format identity: the rest of the record', () => {
  it('serves each format as its own feed, keeps Standard\'s feed id, and names decks outside Standard by format', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const s = (await call('GET', '/api/phase/feed')).json;
    const m = (await call('GET', '/api/phase/feed?format=modern')).json;
    expect([s.id, s.format, m.id, m.format]).toEqual(['team-decks', 'standard', 'team-decks-modern', 'modern']);
    expect(s.decks.map((d: any) => [d.name, d.versionId, d.format])).toEqual([['Izzet Prowess (team)', std.version.id, 'standard']]);
    expect(m.decks.map((d: any) => [d.name, d.versionId, d.format])).toEqual([['Izzet Prowess (Modern team)', mod.version.id, 'modern']]);
  });

  it('keeps a match out of a day session of another format', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const games = [{ aOnPlay: true, winner: 'a' }];
    const stdLadder = (await call('POST', '/api/matches', { ladder: true, date: '2026-12-14', aVersionId: std.version.id, bDeck: 'Golgari', games })).json;
    const modLadder = (await call('POST', '/api/matches', { ladder: true, date: '2026-12-14', aVersionId: mod.version.id, bDeck: 'Energy', games })).json;
    expect(stdLadder.sessionId).not.toBe(modLadder.sessionId);
    expect((await call('PATCH', `/api/matches/${modLadder.id}`, { sessionId: stdLadder.sessionId })).status).toBe(400);
  });

  it('refuses a record with an unknown format, and files one without a format as Standard, tagged', async () => {
    expect((await call('POST', '/api/ingest/match', record({ format: 'vintage' }), team)).status).toBe(400);
    expect((await call('POST', '/api/ingest/match', record({ format: 'Modern' }), team)).status).toBe(400);
    const r = await call('POST', '/api/ingest/match', record(), team);
    expect(r.status).toBe(201);
    expect(store.get<any>('matches', r.json.matchId)).toMatchObject({ format: 'standard', tags: ['format-not-reported'] });
  });

  it('keeps a match in its format when the same record arrives again with another', async () => {
    const rec = record({ format: 'standard' });
    expect((await call('POST', '/api/ingest/match', rec, team)).status).toBe(201);
    expect((await call('POST', '/api/ingest/match', { ...rec, format: 'modern' }, team)).status).toBe(400);
    expect((await call('POST', '/api/ingest/match', rec, team)).status).toBe(200);
  });

  it('moves a logged match to a deck of another format only with its opponent', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const s = await session();
    const m = (await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bDeck: 'Golgari', games: [{ aOnPlay: true, winner: 'a' }] })).json;
    expect((await call('PATCH', `/api/matches/${m.id}`, { aVersionId: mod.version.id })).status).toBe(400);
    const moved = await call('PATCH', `/api/matches/${m.id}`, { aVersionId: mod.version.id, bDeck: 'Golgari' });
    expect(moved.status).toBe(200);
    expect(moved.json.format).toBe('modern');
    expect(store.get<any>('decks', moved.json.bDeckId).format).toBe('modern');
  });

  it('an engine match keeps the format the game was played in', async () => {
    await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const r = (await call('POST', '/api/ingest/match', record({ format: 'standard' }), team)).json;
    const res = await call('PATCH', `/api/matches/${r.matchId}`, { aVersionId: mod.version.id, bDeck: 'Golgari' });
    expect(res.status).toBe(400);
  });

  it('carries the format into the spreadsheet, the decision export and the version list', async () => {
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const s = await session();
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: mod.version.id, bDeck: 'Energy', games: [{ aOnPlay: true, winner: 'a' }] });
    const csv = (await call('GET', '/api/export/matches.csv')).json as string;
    expect(csv.split('\r\n')[1].split(',')[1]).toBe('modern');
    const versions = (await call('GET', '/api/versions')).json;
    expect(versions.find((v: any) => v.id === mod.version.id).format).toBe('modern');
  });

  it('keeps simulated results apart by format', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', izzet);
    const side = (list: string, name: string) => ({ name, hash: name, pilot: 'heuristic', list, unverified: [] });
    const study = (id: string, a: string, b: string) => ({
      id, a: side(a, 'A'), b: side(b, 'B'), base_seed: 1, pairs: 10, unit: 'bo3', games: { w: 6, l: 4, d: 0 }, win_rate: { p: 0.6, lo: 0.3, hi: 0.8 },
      unresolved_range: [0.6, 0.6], on_play: { w: 3, l: 2, d: 0 }, on_draw: { w: 3, l: 2, d: 0 }, game1: { w: 6, l: 4, d: 0 }, post_board: null, matches: null,
      unresolved: { unfinished: 0, engine_errors: 0, samples: [] }, mean_turns: 8, label: 'x', caveats: [], digest: 'd', replay_check: 'ok',
    });
    const rep = (format: string | undefined, id: string) => ({ tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, ...(format ? { format } : {}), studies: [study(id, izzet, otherList)], controls: [] });
    expect((await call('POST', '/api/ingest/sim', rep('modern', 's-mod'), team)).status).toBe(201);
    expect((await call('POST', '/api/ingest/sim', rep(undefined, 's-std'), team)).status).toBe(201);
    const modern = (await call('GET', '/api/analytics/sim-matrix?format=modern')).json;
    expect(modern.rows.map((r: any) => r.deck.id)).toContain(mod.deck.id);
    expect(modern.rows.map((r: any) => r.deck.id)).not.toContain(std.deck.id);
    const standard = (await call('GET', '/api/analytics/sim-matrix')).json;
    expect(standard.rows.map((r: any) => r.deck.id)).toContain(std.deck.id);
    expect(standard.rows.map((r: any) => r.deck.id)).not.toContain(mod.deck.id);
  });

  it('limits the grid to a date range, for a format that rotates', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const before = (await call('POST', '/api/sessions', { title: 'Before', mode: 'counted', date: '2027-01-20' })).json;
    const after = (await call('POST', '/api/sessions', { title: 'After', mode: 'counted', date: '2027-02-02' })).json;
    await call('POST', '/api/matches', { sessionId: before.id, aVersionId: std.version.id, bDeck: 'Golgari', games: [{ aOnPlay: true, winner: 'a' }] });
    await call('POST', '/api/matches', { sessionId: after.id, aVersionId: std.version.id, bDeck: 'Golgari', games: [{ aOnPlay: true, winner: 'b' }] });
    const since = (await call('GET', '/api/analytics/matrix?modes=counted&from=2027-01-29')).json;
    expect(Object.values(since.rows[0].cells).map((c: any) => c.matches)).toEqual([{ w: 0, l: 1, d: 0 }]);
    const until = (await call('GET', '/api/analytics/matrix?modes=counted&to=2027-01-28')).json;
    expect(Object.values(until.rows[0].cells).map((c: any) => c.matches)).toEqual([{ w: 1, l: 0, d: 0 }]);
    expect((await call('GET', '/api/analytics/matrix?from=Jan')).status).toBe(400);
  });
});

describe('format backfill and the Standard reconciliation', () => {
  /** A match as stored before matches carried a format. */
  const legacy = (id: string, sessionId: string, aVersionId: string, b: { bDeckId?: string; bVersionId?: string }, winner: 'a' | 'b', extra: Record<string, unknown> = {}) =>
    store.put('matches', { id, sessionId, aVersionId, ...b, games: [{ number: 1, aOnPlay: true, winner }, { number: 2, aOnPlay: false, winner }], complete: true, source: 'manual', notes: '', tags: [], createdAt: '2026-12-01T00:00:00Z', ...extra });

  async function standardStore() {
    const ours = await deck('Izzet Prowess', 'standard', izzet);
    const opp = await deck('Golgari', 'standard', otherList, 'gauntlet');
    await call('PATCH', `/api/decks/${opp.deck.id}`, { fieldShare: 0.3 });
    const counted = await session('counted');
    const ladder = await session('ladder');
    for (let i = 0; i < 4; i++) legacy(`c${i}`, counted.id, ours.version.id, { bVersionId: opp.version.id, bDeckId: opp.deck.id }, i % 3 ? 'a' : 'b');
    legacy('l1', ladder.id, ours.version.id, { bDeckId: opp.deck.id }, 'b', { lossReasons: ['Mulligans and draws'] });
    legacy('e1', counted.id, ours.version.id, { bVersionId: opp.version.id, bDeckId: opp.deck.id }, 'a', { source: 'engine', engine: { name: 'phase-rs', version: '0.145.0', recordId: 'old-1' } });
    return { ours, opp, counted };
  }

  it('reads older matches in the format their decks share, before anything is written', async () => {
    const { ours } = await standardStore();
    expect(store.all<any>('matches').every((m) => !m.format)).toBe(true);
    const grid = (await call('GET', '/api/analytics/matrix?modes=counted,ladder')).json;
    expect(grid.rows.find((r: any) => r.deck.id === ours.deck.id).cells).not.toEqual({});
    const csv = (await call('GET', '/api/export/matches.csv')).json as string;
    expect(csv.split('\r\n').slice(1, -1).every((row) => row.split(',')[1] === 'standard')).toBe(true);
    // A retried engine record keeps its match, and its format.
    const r = await call('POST', '/api/ingest/match', record({ recordId: 'old-1', format: 'standard' }), team);
    expect(r.json).toMatchObject({ created: false, matchId: 'e1' });
  });

  it('writes the formats once, changes no Standard number, and a second run writes nothing', async () => {
    await standardStore();
    await call('POST', '/api/ingest/sim', { tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, studies: [simStudy('s1')], controls: [] }, team);
    store.put('simStudies', { ...store.all<any>('simStudies')[0], format: undefined });
    const grids = async () => Promise.all(['counted', 'ladder', 'counted,controlled,ladder,rehearsal'].flatMap((modes) => ['1', '0'].map(async (cur) => (await call('GET', `/api/analytics/matrix?modes=${modes}&current=${cur}`)).json)));
    const before = await grids();
    const dry = (await call('GET', '/api/admin/formats', undefined, team)).json;
    expect(dry.plan.matches).toMatchObject({ total: 6, stored: 0, review: [] });
    expect(dry.plan.matches.toWrite).toHaveLength(6);
    expect(dry.plan.studies.toWrite).toHaveLength(1);
    expect(dry.plan.byFormat).toEqual({ standard: 6 });
    expect(dry.reconciliation).toMatchObject({ ok: true, differences: [] });
    expect(dry.reconciliation.counted.before).toBeGreaterThan(0);
    expect(dry.reconciliation.counted.standard).toBe(dry.reconciliation.counted.before);
    expect(store.all<any>('matches').every((m) => !m.format)).toBe(true); // a dry run writes nothing

    const first = applyFormatBackfill(store);
    expect(first.matches.toWrite).toHaveLength(6);
    expect(store.all<any>('matches').every((m) => m.format === 'standard')).toBe(true);
    expect(store.all<any>('simStudies')[0].format).toBe('standard');
    const second = applyFormatBackfill(store);
    expect(second.matches.toWrite).toEqual([]);
    expect(second.studies.toWrite).toEqual([]);
    expect(second.matches.stored).toBe(6);
    expect(reconcileStandard(store)).toMatchObject({ ok: true, differences: [] });
    expect(await grids()).toEqual(before);
  });

  it('leaves a match whose decks disagree for review, and counts it nowhere', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const modOpp = await deck('Energy', 'modern', modernList, 'gauntlet');
    const s = await session('counted');
    legacy('x1', s.id, std.version.id, { bDeckId: modOpp.deck.id }, 'a');
    legacy('x2', s.id, 'no-such-version', { bDeckId: modOpp.deck.id }, 'a');
    const plan = planFormatBackfill(store);
    expect(plan.matches.toWrite).toEqual([]);
    expect(plan.matches.review.map((r) => r.id).sort()).toEqual(['x1', 'x2']);
    expect(plan.matches.review.find((r) => r.id === 'x1')!.reason).toMatch(/different formats/);
    applyFormatBackfill(store);
    expect(store.get<any>('matches', 'x1').format).toBeUndefined();
    for (const f of ['standard', 'modern']) {
      const grid = (await call('GET', `/api/analytics/matrix?modes=counted&format=${f}`)).json;
      expect(grid.rows.every((r: any) => Object.keys(r.cells).length === 0)).toBe(true);
    }
    // The pooled grid from before counted it, so the reconciliation reports the difference.
    expect(reconcileStandard(store).ok).toBe(false);
  });

  it('lists a session holding matches of two formats', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const s = await session('controlled');
    const games = [{ aOnPlay: true, winner: 'a' }];
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: std.version.id, bDeck: 'Golgari', games });
    await call('POST', '/api/matches', { sessionId: s.id, aVersionId: mod.version.id, bDeck: 'Energy', games });
    expect(planFormatBackfill(store).mixedSessions).toEqual([{ id: s.id, title: 'S', date: s.date, formats: ['modern', 'standard'] }]);
  });

  it('keeps older day sessions for Standard and writes that down', async () => {
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const old = store.put('sessions', { id: 'old-ladder', title: 'Leagues and ladder', date: '2026-12-01', mode: 'ladder', notes: '', createdAt: '2026-12-01T00:00:00Z' });
    const m = (await call('POST', '/api/matches', { ladder: true, date: '2026-12-01', aVersionId: mod.version.id, bDeck: 'Energy', games: [{ aOnPlay: true, winner: 'a' }] })).json;
    expect(m.sessionId).not.toBe(old.id);
    expect((await call('PATCH', `/api/matches/${m.id}`, { sessionId: old.id })).status).toBe(400);
    expect((await call('POST', '/api/ingest/match', record({ format: 'modern', sessionId: old.id }), team)).status).toBe(400);
    expect(planFormatBackfill(store).sessions.toWrite).toEqual([{ id: old.id, format: 'standard' }]);
    applyFormatBackfill(store);
    expect(store.get<any>('sessions', old.id).format).toBe('standard');
    expect(applyFormatBackfill(store).sessions.toWrite).toEqual([]);
  });

  it('lets an unsettled older match be edited, and settles it when a deck changes', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const stdOpp = await deck('Golgari', 'standard', otherList, 'gauntlet');
    const modOpp = await deck('Energy', 'modern', modernList, 'gauntlet');
    const s = await session('counted');
    legacy('u1', s.id, std.version.id, { bVersionId: modOpp.version.id, bDeckId: modOpp.deck.id }, 'a', { source: 'engine', engine: { name: 'phase-rs', version: '0.145.0', recordId: 'u1' } });
    expect((await call('PATCH', '/api/matches/u1', { notes: 'hi' })).status).toBe(200);
    expect((await call('PATCH', '/api/matches/u1', { modeOverride: 'exploration' })).status).toBe(200);
    expect(store.get<any>('matches', 'u1')).toMatchObject({ notes: 'hi', modeOverride: 'exploration' });
    expect(store.get<any>('matches', 'u1').format).toBeUndefined();
    expect((await call('PATCH', '/api/matches/u1', { bVersionId: stdOpp.version.id })).json).toMatchObject({ format: 'standard', bDeckId: stdOpp.deck.id });
  });

  it('flags a study the Standard grid would lose, and ignores a Modern deck with no results', async () => {
    await deck('Izzet Prowess', 'standard', izzet);
    await deck('Izzet Prowess', 'modern', modernList);
    expect(reconcileStandard(store)).toMatchObject({ ok: true, differences: [] });
    const a = await deck('Burn', 'modern', izzet.replace('4 Opt', '4 Negate'), 'gauntlet');
    const b = await deck('Energy', 'modern', otherList.replace('4 Opt', '4 Abrade'), 'gauntlet');
    const { aVersionId, bVersionId, ...rest } = { aVersionId: a.version.id, bVersionId: b.version.id, ...simDoc() };
    store.put('simStudies', { ...rest, aVersionId, bVersionId });
    const rec = reconcileStandard(store);
    expect(rec.ok).toBe(false);
    expect(planFormatBackfill(store).studies.toWrite).toEqual([{ id: 'legacy-study', format: 'modern' }]);
  });

  it('reads outside data in its own format, Standard by default', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const opp = await deck('Golgari', 'standard', otherList, 'gauntlet');
    await deck('Izzet Prowess', 'modern', modernList);
    await deck('Golgari', 'modern', otherList, 'gauntlet');
    const report = { id: 'mtgdecks-1', source: 'MTGDecks', window: '60 days', fetchedAt: '2026-12-14', label: 'outside', archetypes: {}, cells: [{ a: 'Izzet Prowess', b: 'Golgari', wins: 55, n: 100 }] };
    expect((await call('POST', '/api/ingest/outside', report, team)).status).toBeLessThan(300);
    const grid = (await call('GET', '/api/analytics/outside')).json;
    expect(grid.rows.map((r: any) => r.deck.id).sort()).toEqual([std.deck.id, opp.deck.id].sort());
    expect((await call('GET', '/api/analytics/outside?format=modern')).json.rows).toEqual([]);
    expect((await call('POST', '/api/ingest/outside', { ...report, format: 'Modern' }, team)).status).toBe(400);
    expect(reconcileStandard(store).outsideGrids).toBe(1);
  });

  it('refuses a simulated study sent again under another format', async () => {
    expect((await call('POST', '/api/ingest/sim', { tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, studies: [simStudy('s2')], controls: [] }, team)).status).toBe(201);
    expect((await call('POST', '/api/ingest/sim', { tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, format: 'modern', studies: [simStudy('s2')], controls: [] }, team)).status).toBe(400);
  });

  it('snapshots the database before an admin writes formats', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'fmt-'));
    store = new Store(path.join(dir, 'workspace.sqlite'));
    app = createApp({ store, cards, teamPassword: 'team-secret' });
    cookie = '';
    expect((await call('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
    await standardStore();
    const r = await call('POST', '/api/admin/formats/backfill', undefined, team);
    expect(r.json.plan.matches.toWrite).toHaveLength(6);
    expect(r.json.reconciliation.ok).toBe(true);
    expect(readdirSync(dir)).toContain(r.json.snapshot);
    // The snapshot is the database as it was: no formats written.
    const before = new Store(path.join(dir, r.json.snapshot));
    expect(before.all<any>('matches').every((m) => !m.format)).toBe(true);
    before.close();
    // Nothing left to write, so a second press takes no snapshot.
    expect((await call('POST', '/api/admin/formats/backfill', undefined, team)).json.snapshot).toBeUndefined();
    store.close();
    rmSync(dir, { recursive: true, force: true });
  });

  it('is for admins only', async () => {
    // Sam, the first profile, is an admin; Ana is not.
    expect((await call('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
    expect((await call('GET', '/api/admin/formats')).status).toBe(403);
    expect((await call('POST', '/api/admin/formats/backfill')).status).toBe(403);
  });
});

/** A stored study, as it looked before studies carried a format. */
function simDoc() {
  const r = { w: 6, l: 4, d: 0 };
  return { id: 'legacy-study', studyId: 'legacy-study', tool: { name: 'hillsim', version: '1' }, engine: { name: 'antikythera', version: '1' }, aPilot: 'heuristic', bPilot: 'heuristic', unit: 'bo3', pairs: 10, baseSeed: 1, games: r, winRate: { p: 0.6, lo: 0.3, hi: 0.8 }, unresolvedRange: [0.6, 0.6], onPlay: r, onDraw: r, game1: r, unresolved: { unfinished: 0, engineErrors: 0 }, meanTurns: 8, label: 'x', caveats: [], unverified: { a: 0, b: 0 }, controls: {}, digest: 'd', replayCheck: 'ok', receivedAt: '2026-12-01T00:00:00Z' };
}

function simStudy(id: string) {
  const side = (list: string, name: string) => ({ name, hash: name, pilot: 'heuristic', list, unverified: [] });
  return {
    id, a: side(izzet, 'A'), b: side(otherList, 'B'), base_seed: 1, pairs: 10, unit: 'bo3', games: { w: 6, l: 4, d: 0 }, win_rate: { p: 0.6, lo: 0.3, hi: 0.8 },
    unresolved_range: [0.6, 0.6], on_play: { w: 3, l: 2, d: 0 }, on_draw: { w: 3, l: 2, d: 0 }, game1: { w: 6, l: 4, d: 0 }, post_board: null, matches: null,
    unresolved: { unfinished: 0, engine_errors: 0, samples: [] }, mean_turns: 8, label: 'x', caveats: [], digest: 'd', replay_check: 'ok',
  };
}
