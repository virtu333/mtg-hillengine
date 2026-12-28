import { mkdtempSync, readFileSync, existsSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { seedDecks } from '../server/seed.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

// Modern games before every Modern card works: an admin turns the format on, its meta decks
// are added once, Play launches Modern decks under names that can't take a Standard deck's,
// and every deck says which of its cards may not work right.

let app: ReturnType<typeof createApp>;
let store: Store;
let jar: Record<string, string> = {};
let who = 'sam';
const call = async (method: string, url: string, body?: unknown) => {
  const res = await app.request(`http://ws.test${url}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar[who] ? { cookie: jar[who] } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc) jar[who] = sc.split(';')[0];
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const as = async <T>(name: string, fn: () => Promise<T>) => { const was = who; who = name; try { return await fn(); } finally { who = was; } };

/** Legal in Modern only: Fire // Ice is not Standard-legal in the fixtures. */
const modernList = izzet.replace('4 Opt', '4 Fire // Ice');

function modernManifest() {
  const dir = mkdtempSync(path.join(tmpdir(), 'seed-modern-'));
  writeFileSync(path.join(dir, 'izzet.txt'), modernList);
  const file = path.join(dir, 'modern-meta.json');
  writeFileSync(file, JSON.stringify({ id: 'modern-test', format: 'modern', source: 'test', decks: [
    { name: 'Izzet Prowess', kind: 'gauntlet', fieldShare: 0.07, file: 'izzet.txt' },
  ] }));
  return file;
}

let seeded: string[] = [];
beforeEach(async () => {
  jar = {}; who = 'sam'; seeded = [];
  store = new Store(':memory:');
  const manifest = modernManifest();
  app = createApp({
    store, cards, teamPassword: 'team-secret', auth: { gameUrl: 'https://game.test' },
    // Fire is the face that falls short; the deck lists the card as "Fire // Ice".
    cardGaps: { fire: 'Not supported yet: “Fire deals 2 damage divided as you choose.”' },
    seedFormat: (f) => { seeded.push(f); return f === 'modern' ? seedDecks(store, cards, manifest) : undefined; },
  });
  // The first profile is an admin; Ana is not.
  expect((await call('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  expect((await as('ana', () => call('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' }))).status).toBe(201);
});

const deck = async (name: string, format: string, text: string) => (await call('POST', '/api/decks', { name, format, text })).json;
const setModern = (on: boolean) => call('PUT', '/api/admin/play-formats', { format: 'modern', on });

describe('Modern games behind an admin setting', () => {
  it('refuses Modern decks until an admin turns Modern on, then launches them under a Modern name', async () => {
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    expect((await call('GET', '/api/meta')).json.playFormats).toEqual(['standard']);
    const off = await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'bot' });
    expect(off.status).toBe(400);
    expect(off.json.error).toMatch(/Modern games are off/);

    expect((await setModern(true)).status).toBe(200);
    expect((await call('GET', '/api/meta')).json.playFormats).toEqual(['standard', 'modern']);
    const on = await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'bot' });
    expect(on.status).toBe(200);
    const url = new URL(on.json.url);
    expect(url.searchParams.get('format')).toBe('Modern');
    // The link names the deck exactly as the Modern feed lists it.
    const feed = (await call('GET', '/api/phase/feed?format=modern')).json;
    expect(feed.decks.map((d: any) => d.name)).toEqual([url.searchParams.get('deck')]);
    expect(url.searchParams.get('deck')).toBe('Izzet Prowess (Modern team)');

    // Turning it off hides it from Play again; the decks stay.
    await setModern(false);
    expect((await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'bot' })).status).toBe(400);
    expect((await call('GET', '/api/decks')).json.some((d: any) => d.id === mod.deck.id)).toBe(true);
  });

  it('plays Modern with open lists even when the request asks for closed ones', async () => {
    // Closed lists mean "one of the team's decks", which only Standard has; the Play sheet may still hold "closed" from a Standard game.
    await setModern(true);
    const mod = await deck('Sam Prowess', 'modern', modernList);
    const bot = await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'bot', lists: 'closed' });
    expect(new URL(bot.json.url).searchParams.get('lists')).toBeNull();
    const hosted = await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'teammate', host: true, lists: 'closed' });
    expect(hosted.json.game.lists).toBe('open');
    const std = await deck('Sam Izzet', 'standard', izzet);
    const closed = await call('POST', '/api/play', { versionId: std.version.id, opponent: 'bot', lists: 'closed' });
    expect(new URL(closed.json.url).searchParams.get('lists')).toBe('closed');
  });

  it('lets only admins change formats, and never Standard', async () => {
    expect((await as('ana', () => setModern(true))).status).toBe(403);
    expect((await call('PUT', '/api/admin/play-formats', { format: 'standard', on: false })).status).toBe(400);
    expect((await call('PUT', '/api/admin/play-formats', { format: 'limited', on: true })).status).toBe(400);
    expect((await call('PUT', '/api/admin/play-formats', { format: 'modern', on: 'yes' })).status).toBe(400);
    expect((await call('GET', '/api/meta')).json.playFormats).toEqual(['standard']);
  });

  it('adds the meta decks when turned on, once, beside a Standard deck of the same name', async () => {
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const r = await setModern(true);
    expect(r.json.seeded.added).toEqual(['Izzet Prowess']);
    await setModern(false);
    expect((await setModern(true)).json.seeded.added).toEqual([]);
    const decks = (await call('GET', '/api/decks')).json.filter((d: any) => d.name === 'Izzet Prowess');
    expect(decks.map((d: any) => [d.format, d.kind]).sort()).toEqual([['modern', 'gauntlet'], ['standard', 'ours']]);
    // The Standard deck kept its one list.
    expect(store.all<any>('versions').filter((v) => v.deckId === std.deck.id)).toHaveLength(1);
    expect(seeded).toEqual(['modern', 'modern']);
  });

  it('keeps teammates in one format per game: a Standard deck cannot join a Modern game', async () => {
    await setModern(true);
    const mod = await deck('Sam Prowess', 'modern', modernList);
    const hosted = await call('POST', '/api/play', { versionId: mod.version.id, opponent: 'teammate', host: true, lists: 'open' });
    expect(hosted.status).toBe(200);
    expect(hosted.json.game.format).toBe('modern');
    // The host's game page checks in, so the game is waiting.
    expect((await call('POST', '/api/auth/lobby', { id: hosted.json.game.id, status: 'waiting' })).status).toBe(200);
    const anaStd = await as('ana', () => deck('Ana Izzet', 'standard', izzet));
    const join = await as('ana', () => call('POST', '/api/play', { versionId: anaStd.version.id, opponent: 'teammate', join: hosted.json.game.id }));
    expect(join.status).toBe(400);
    expect(join.json.error).toMatch(/Modern/);
    const anaMod = await as('ana', () => deck('Ana Prowess', 'modern', modernList));
    const ok = await as('ana', () => call('POST', '/api/play', { versionId: anaMod.version.id, opponent: 'teammate', join: hosted.json.game.id }));
    expect(ok.status).toBe(200);
    expect(new URL(ok.json.url).searchParams.get('format')).toBe('Modern');
  });

  it('counts a Modern game left as it was only when neither list has a known card problem', async () => {
    await setModern(true);
    const clean = await deck('Clean', 'modern', izzet);
    const gapped = await deck('Gapped', 'modern', modernList);
    const host = async (v: string, body: object) => (await call('POST', '/api/play', { versionId: v, opponent: 'teammate', host: true, ...body })).json.game;
    const join = (id: string, v: string) => as('ana', async () => (await call('POST', '/api/play', { versionId: v, opponent: 'teammate', join: id })).json.game);
    const wait = (id: string) => call('POST', '/api/auth/lobby', { id, status: 'waiting' });
    let g = await host(clean.version.id, { mode: 'counted', modeAuto: true });
    expect(g).toMatchObject({ mode: 'counted', modeAuto: true });
    await wait(g.id);
    // Ana takes the seat with a list that has a problem card, then again with a clean one.
    expect((await join(g.id, gapped.version.id)).mode).toBe('practice');
    expect((await join(g.id, clean.version.id)).mode).toBe('counted');
    // A host who picked Counted keeps it.
    g = await host(clean.version.id, { mode: 'counted' });
    await wait(g.id);
    expect((await join(g.id, gapped.version.id)).mode).toBe('counted');
    // The host's own list has a problem card: not counted, whoever joins.
    g = await host(gapped.version.id, { mode: 'practice', modeAuto: true });
    await wait(g.id);
    expect((await join(g.id, clean.version.id)).mode).toBe('practice');
  });

  it('keeps a question to its format', async () => {
    await setModern(true);
    const mod = await deck('Clean', 'modern', izzet);
    const std = await deck('Izzet', 'standard', izzet);
    const old = (await call('POST', '/api/questions', { title: 'From before formats' })).json;
    store.put('questions', { ...store.get<any>('questions', old.id), format: undefined });
    const q = (await call('POST', '/api/questions', { title: 'Consign main?', format: 'modern' })).json;
    expect(q.format).toBe('modern');
    const host = (v: string, questionId: string) => call('POST', '/api/play', { versionId: v, opponent: 'teammate', host: true, mode: 'question', questionId });
    expect((await host(mod.version.id, q.id)).status).toBe(200);
    expect((await host(std.version.id, q.id)).status).toBe(400);
    expect((await host(std.version.id, old.id)).status).toBe(200);
    expect((await host(mod.version.id, old.id)).status).toBe(400);
    expect((await call('PATCH', `/api/questions/${q.id}`, { format: 'vintage' })).status).toBe(400);
  });

  it('says which cards may not work right, by either face of a two-faced card', async () => {
    const mod = await deck('Izzet Prowess', 'modern', modernList);
    const std = await deck('Izzet Prowess', 'standard', izzet);
    const detail = (await call('GET', `/api/decks/${mod.deck.id}`)).json;
    expect(detail.versions[0].gaps).toEqual([{ name: 'Fire // Ice', why: expect.stringContaining('Fire deals 2') }]);
    const list = (await call('GET', '/api/decks')).json;
    expect(list.find((d: any) => d.id === mod.deck.id).latest.gaps).toEqual(['Fire // Ice']);
    expect(list.find((d: any) => d.id === std.deck.id).latest.gaps).toEqual([]);
  });

  it('lists each session under the formats its matches were played in', async () => {
    const s = (await call('POST', '/api/sessions', { title: 'Night', mode: 'counted' })).json;
    expect((await call('GET', '/api/sessions')).json.find((x: any) => x.id === s.id).formats).toEqual([]);
  });
});

describe('the Modern starting decks', () => {
  it('are a Modern manifest whose files are all there', () => {
    const file = path.join(__dirname, '..', 'seed', 'modern-meta.json');
    const m = JSON.parse(readFileSync(file, 'utf8'));
    expect(m.format).toBe('modern');
    expect(m.decks.length).toBeGreaterThanOrEqual(5);
    for (const d of m.decks) expect(existsSync(path.join(path.dirname(file), d.file))).toBe(true);
    // None pinned: the team picks its Modern focus decks.
    expect(m.decks.every((d: any) => d.kind === 'gauntlet')).toBe(true);
  });
});
