import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import { pageText, privateAddress, seedEvents, type ReaderClient } from '../server/events.ts';
import { Store } from '../server/store.ts';
import { EVENT_SEED, eventPlan, similarEvents, testingWindow, type TourEvent } from '../shared/events.ts';
import type { Deck, Match, PinChange, Session } from '../shared/model.ts';
import { winRate } from '../shared/stats.ts';
import { cards, izzet } from './fixtures.ts';

// Events: the shared tournament list, plans and results, and reading a pasted link or screenshot.

let app: ReturnType<typeof createApp>;
let store: Store;
type Jar = { cookie: string };
const sam: Jar = { cookie: '' }; // first profile: admin
const ana: Jar = { cookie: '' };
const call = async (jar: Jar | null, method: string, path: string, body?: unknown) => {
  const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar?.cookie ? { cookie: jar.cookie } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
  const sc = res.headers.getSetCookie()[0];
  if (sc && jar) jar.cookie = sc.split(';')[0];
  return { status: res.status, json: await res.json() as any };
};

let reply: Record<string, unknown>;
let sent: any[];
const client = {
  beta: { messages: { create: async (params: any) => { sent.push(params); return { model: params.model, stop_reason: 'end_turn', usage: { input_tokens: 2000, output_tokens: 300 }, content: [{ type: 'text', text: JSON.stringify(reply) }] }; } } },
} as unknown as ReaderClient;
const page = `<html><head><title>January RCQ</title><script>alert(1)</script></head><body><h1>January RCQ</h1><p>Sunday Jan 17 &amp; 11am</p></body></html>`;

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-12-15T12:00:00Z'));
  for (const j of [sam, ana]) j.cookie = '';
  sent = [];
  reply = { name: 'January RCQ', start: '2027-01-17', end: '', time: '11:00 AM', kind: 'local', format: 'pioneer', place: 'Newington, CT', entry: 'open', notes: '' };
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret', auth: { publicUrl: 'https://ws.test' }, events: { client, fetchPage: async () => page } });
  for (const [jar, name] of [[sam, 'Sam'], [ana, 'Ana']] as const) {
    expect((await call(jar, 'POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  }
});
afterEach(() => vi.useRealTimers());

describe('event list', () => {
  it('seeds the big events once, and never re-adds one the team deleted', async () => {
    expect(seedEvents(store).added).toHaveLength(EVENT_SEED.length);
    const list = (await call(ana, 'GET', '/api/events')).json as TourEvent[];
    const stl = list.find((e) => e.name === 'SCG CON St. Louis')!;
    expect(stl).toMatchObject({ start: '2027-01-22', end: '2027-01-24', format: 'standard', entry: 'invite', target: true });
    expect(list.map((e) => e.start)).toEqual([...list.map((e) => e.start)].sort());
    expect((await call(sam, 'DELETE', `/api/events/${list[0].id}`)).status).toBe(200);
    expect(seedEvents(store)).toEqual({ added: [], updated: [] });
    expect((await call(ana, 'GET', '/api/events')).json).toHaveLength(EVENT_SEED.length - 1);
  });

  it('updates seeded events nobody edited when the seed changes, keeping plans', async () => {
    seedEvents(store);
    const all = () => store.all<TourEvent>('events');
    const stl = all().find((e) => e.seedKey === 'scgcon-st-louis-2027')!;
    const sd = all().find((e) => e.seedKey === 'scgcon-san-diego-2027')!;
    const mpls = all().find((e) => e.seedKey === 'scgcon-minneapolis-2027')!;
    await call(ana, 'PUT', `/api/events/${stl.id}/going`, { status: 'going' });
    await call(ana, 'PATCH', `/api/events/${sd.id}`, { notes: 'Our notes' });
    // An event seeded before seedHash existed, never saved since.
    store.put<TourEvent>('events', { ...mpls, seedHash: undefined, name: 'SCG CON Minneapolis', start: '2027-01-08' });
    const seed = EVENT_SEED.find((e) => e.seedKey === 'scgcon-st-louis-2027')!;
    const was = seed.place;
    seed.place = 'St. Louis, MO';
    EVENT_SEED.find((e) => e.seedKey === 'scgcon-san-diego-2027')!.place = 'Somewhere else';
    try {
      const r = seedEvents(store);
      expect(r.added).toEqual([]);
      expect(r.updated.sort()).toEqual(['Magic Spotlight: Star Trek', 'SCG CON St. Louis']);
      expect(store.get<TourEvent>('events', stl.id)).toMatchObject({ place: 'St. Louis, MO', people: { Ana: 'going' } });
      expect(store.get<TourEvent>('events', sd.id)).toMatchObject({ place: 'San Diego, CA', notes: 'Our notes' });
      expect(store.get<TourEvent>('events', mpls.id)).toMatchObject({ name: 'Magic Spotlight: Star Trek', start: '2027-01-09' });
      expect(seedEvents(store).updated).toEqual([]);
    } finally { seed.place = was; EVENT_SEED.find((e) => e.seedKey === 'scgcon-san-diego-2027')!.place = 'San Diego, CA'; }
  });

  it('adds, edits, marks going and maybe, and keeps past events apart', async () => {
    const e = (await call(ana, 'POST', '/api/events', { name: 'RCQ', start: '2027-01-17', kind: 'local', format: 'pioneer', place: 'Newington, CT', going: true })).json;
    expect(e).toMatchObject({ end: '2027-01-17', people: { Ana: 'going' }, addedBy: 'Ana', entry: 'open' });
    expect((await call(ana, 'POST', '/api/events', { name: 'Bad', start: 'soon', kind: 'local' })).status).toBe(400);
    expect((await call(ana, 'POST', '/api/events', { name: 'Bad', start: '2027-01-17', kind: 'paper' })).status).toBe(400);
    expect((await call(ana, 'POST', '/api/events', { name: 'Bad', start: '2027-01-17', end: '2027-01-16', kind: 'local' })).status).toBe(400);
    await call(sam, 'PUT', `/api/events/${e.id}/going`, { status: 'maybe' });
    const after = (await call(sam, 'PUT', `/api/events/${e.id}/going`, { status: null })).json;
    expect(after.people).toEqual({ Ana: 'going' });
    expect((await call(sam, 'PATCH', `/api/events/${e.id}`, { place: 'Newington, CT (back room)', testingFrom: '2026-12-01' })).json.testingFrom).toBe('2026-12-01');
    await call(ana, 'POST', '/api/events', { name: 'Old PTQ', start: '2026-11-01', kind: 'local' });
    expect((await call(ana, 'GET', '/api/events')).json.map((x: any) => x.name)).toEqual(['RCQ']);
    expect((await call(ana, 'GET', '/api/events?past=1')).json.map((x: any) => x.name)).toEqual(['Old PTQ']);
  });

  it('only the person who added an event or an admin deletes it', async () => {
    const e = (await call(sam, 'POST', '/api/events', { name: 'Store champs', start: '2027-01-10', kind: 'local' })).json;
    expect((await call(ana, 'DELETE', `/api/events/${e.id}`)).status).toBe(403);
    const mine = (await call(ana, 'POST', '/api/events', { name: 'Mine', start: '2027-01-10', kind: 'local' })).json;
    expect((await call(ana, 'DELETE', `/api/events/${mine.id}`)).status).toBe(200);
    expect((await call(sam, 'DELETE', `/api/events/${e.id}`)).status).toBe(200);
  });

  it('qualifications name the events they get you into', async () => {
    const stl = (await call(ana, 'POST', '/api/events', { name: 'SCG CON St. Louis', start: '2027-01-22', end: '2027-01-24', kind: 'national', format: 'standard' })).json;
    const q = (await call(ana, 'POST', '/api/qualifications', { what: 'Regional Championship, Standard', how: 'RCQ, Nov 8', eventIds: [stl.id, 'nope'] })).json;
    expect(q).toMatchObject({ player: 'Ana', eventIds: [stl.id] });
    expect((await call(ana, 'GET', `/api/events/${stl.id}`)).json.qualified).toEqual(['Ana']);
    expect((await call(null, 'DELETE', `/api/qualifications/${q.id}`)).status).toBe(401);
    expect((await call(ana, 'DELETE', `/api/qualifications/${q.id}`)).status).toBe(200);
  });

  it('flags a likely duplicate', () => {
    const e = { id: 'x', name: 'January RCQ', start: '2027-01-17', place: 'Newington, CT' } as TourEvent;
    expect(similarEvents([e], { name: 'RCQ', start: '2027-01-17', place: 'Newington CT' })).toHaveLength(1);
    expect(similarEvents([e], { name: 'RCQ', start: '2027-01-20', place: 'Newington' })).toHaveLength(0);
    expect(similarEvents([e], { name: 'Store champs', start: '2027-01-17', place: 'Boston' })).toHaveLength(0);
  });
});

describe('event day', () => {
  it('logs rounds into one tournament session per event, with typed opponent decks', async () => {
    const deck = (await call(ana, 'POST', '/api/decks', { name: 'Izzet Prowess', text: izzet })).json.deck;
    const v = ((await call(ana, 'GET', '/api/versions')).json as { id: string; deckId: string }[]).find((x) => x.deckId === deck.id)!;
    const e = (await call(ana, 'POST', '/api/events', { name: 'Friday Standard', start: '2026-12-15', kind: 'local', format: 'standard', going: true })).json;
    expect(e.people).toEqual({ Ana: 'going' });
    expect((await call(ana, 'GET', `/api/events/${e.id}`)).json.session).toBeNull();
    expect((await call(null, 'POST', `/api/events/${e.id}/session`)).status).toBe(401);
    const s = (await call(ana, 'POST', `/api/events/${e.id}/session`)).json;
    expect(s).toMatchObject({ title: 'Friday Standard', mode: 'tournament', format: 'standard', eventId: e.id });
    expect((await call(sam, 'POST', `/api/events/${e.id}/session`)).json.id).toBe(s.id);
    expect((await call(ana, 'GET', `/api/events/${e.id}`)).json.session).toBe(s.id);

    const games = [{ winner: 'a', aOnPlay: true }, { winner: 'b', aOnPlay: false }, { winner: 'a', aOnPlay: true }];
    const m = await call(ana, 'POST', '/api/matches', { sessionId: s.id, aVersionId: v.id, aPlayer: 'Ana', bDeck: 'Five-Color Dragons Brew', games, complete: true });
    expect(m.status).toBe(201);
    const jank = store.get<Deck>('decks', m.json.bDeckId)!;
    expect(jank).toMatchObject({ name: 'Five-Color Dragons Brew', format: 'standard' });
    // Rounds count in Matchups as tournament games.
    const grid = (await call(ana, 'GET', '/api/analytics/matrix?modes=tournament&format=standard')).json;
    expect(JSON.stringify(grid)).toContain('Five-Color Dragons Brew');

    // Each player saves their own finish without dropping anyone else's.
    await call(sam, 'PUT', `/api/events/${e.id}/result`, { finish: 'Top 8', record: '3-1' });
    const after = (await call(ana, 'PUT', `/api/events/${e.id}/result`, { finish: 'Dropped', record: '1–0', deckId: deck.id })).json;
    expect(after.results).toEqual([
      { player: 'Sam', record: '3-1', finish: 'Top 8', notes: '' },
      { player: 'Ana', record: '1–0', finish: 'Dropped', notes: '', deckId: deck.id },
    ]);
  });

  it('needs a format before rounds can be logged', async () => {
    const e = (await call(ana, 'POST', '/api/events', { name: 'Cube night', start: '2026-12-15', kind: 'local', format: 'other' })).json;
    expect((await call(ana, 'POST', `/api/events/${e.id}/session`)).json.error).toBe("Set the event's format first.");
  });
});

describe('event plan', () => {
  it('replays pins across the testing window and counts games by deck', () => {
    const deck = (id: string, focus?: boolean): Deck => ({ id, name: id, format: 'standard', kind: 'gauntlet', focus, createdAt: '2026-11-01' });
    const decks = [deck('Dimir', true), deck('Landfall', false), deck('Momo', true), deck('Never')];
    const pins: PinChange[] = [
      { id: '1', deckId: 'Dimir', format: 'standard', focus: true, baseline: true, at: '2026-12-01T00:00:00Z' },
      { id: '2', deckId: 'Landfall', format: 'standard', focus: true, baseline: true, at: '2026-12-01T00:00:00Z' },
      { id: '3', deckId: 'Landfall', format: 'standard', focus: false, by: 'Sam', at: '2026-12-09T10:00:00Z' },
      { id: '4', deckId: 'Momo', format: 'standard', focus: true, by: 'Dave', at: '2026-12-14T10:00:00Z' },
    ];
    const sessions: Session[] = [{ id: 's', title: 'T', date: '2026-12-10', mode: 'counted', notes: '', createdAt: '2026-12-10' }];
    const m = (a: string, b: string, winners: ('a' | 'b')[]): Match => ({ id: a + b, sessionId: 's', format: 'standard', aVersionId: `v-${a}`, bDeckId: b, games: winners.map((w) => ({ number: 1, aOnPlay: true, winner: w })), complete: true, source: 'manual', notes: '', tags: [], createdAt: '2026-12-10', aPlayer: 'Ana', bPlayer: 'Sam' } as Match);
    const plan = eventPlan({ start: '2027-01-22', testingFrom: '2026-12-01', format: 'standard' }, {
      decks, pins, sessions, matches: [m('Dimir', 'Landfall', ['a', 'b', 'a']), m('Dimir', 'Dimir', ['a'])],
      versionDeck: new Map(decks.map((d) => [`v-${d.id}`, d.id])), today: '2026-12-15',
    });
    expect(plan.window).toEqual({ from: '2026-12-01', to: '2027-01-21' });
    const row = (n: string) => plan.rows.find((r) => r.name === n)!;
    expect(row('Dimir')).toMatchObject({ spans: [['2026-12-01', '2026-12-15']], now: true, games: 3, wins: 2, losses: 1, draws: 0 });
    expect(row('Landfall')).toMatchObject({ spans: [['2026-12-01', '2026-12-08']], now: false, games: 3, wins: 1, losses: 2, draws: 0 });
    expect(row('Momo').spans).toEqual([['2026-12-14', '2026-12-15']]);
    expect(plan.rows.find((r) => r.name === 'Never')).toBeUndefined();
    expect(plan.changes.map((c) => [c.deck, c.focus])).toEqual([['Landfall', false], ['Momo', true]]);
    expect(plan).toMatchObject({ games: 4, players: 2 });
    expect(testingWindow({ start: '2027-01-22' })).toEqual({ from: '2026-12-11', to: '2027-01-21' });
  });

  it('counts a draw as half a win, not a loss for both decks', () => {
    const decks: Deck[] = ['A', 'B'].map((id) => ({ id, name: id, format: 'standard', kind: 'gauntlet', focus: true, createdAt: '2026-11-01' }));
    const sessions: Session[] = [{ id: 's', title: 'T', date: '2026-12-10', mode: 'counted', notes: '', createdAt: '2026-12-10' }];
    const match = { id: 'm', sessionId: 's', format: 'standard', aVersionId: 'v-A', bDeckId: 'B', games: [{ number: 1, aOnPlay: true, winner: 'a' }, { number: 2, aOnPlay: false, winner: 'draw' }], complete: true, source: 'manual', notes: '', tags: [], createdAt: '2026-12-10' } as Match;
    const plan = eventPlan({ start: '2027-01-22', testingFrom: '2026-12-01', format: 'standard' }, {
      decks, pins: [], sessions, matches: [match], versionDeck: new Map([['v-A', 'A']]), today: '2026-12-15',
    });
    const rec = (n: string) => { const r = plan.rows.find((x) => x.name === n)!; return { w: r.wins, l: r.losses, d: r.draws }; };
    expect(rec('A')).toEqual({ w: 1, l: 0, d: 1 });
    expect(rec('B')).toEqual({ w: 0, l: 1, d: 1 });
    expect(winRate(rec('A'))).toBe(0.75);
    expect(winRate(rec('B'))).toBe(0.25);
  });

  it('does not show a deck as focus before it was created', () => {
    const decks: Deck[] = [{ id: 'New', name: 'New', format: 'standard', kind: 'gauntlet', focus: true, createdAt: '2026-12-08T15:00:00Z' }];
    const pins: PinChange[] = [{ id: '1', deckId: 'New', format: 'standard', focus: true, baseline: true, at: '2026-12-12T00:00:00Z' }];
    for (const p of [[], pins]) {
      const plan = eventPlan({ start: '2027-01-22', testingFrom: '2026-11-01', format: 'standard' }, {
        decks, pins: p, sessions: [], matches: [], versionDeck: new Map(), today: '2026-12-15',
      });
      expect(plan.rows[0].spans).toEqual([['2026-12-08', '2026-12-15']]);
    }
  });

  it('the event page holds the plan, the lists filed for it and open questions', async () => {
    const stl = (await call(sam, 'POST', '/api/events', { name: 'SCG CON St. Louis', start: '2027-01-22', end: '2027-01-24', kind: 'national', format: 'standard' })).json;
    const v = (await call(sam, 'POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet, kind: 'ours' })).json.version;
    const p = (await call(sam, 'POST', '/api/packets', { event: stl.name, eventId: stl.id, pilot: 'Sam', deckVersionId: v.id })).json;
    await call(sam, 'POST', '/api/packets', { event: stl.name, pilot: 'Sam', deckVersionId: v.id, lineage: p.lineage });
    expect((await call(sam, 'POST', '/api/packets', { event: 'x', eventId: 'nope', pilot: 'Sam', deckVersionId: v.id })).status).toBe(404);
    await call(sam, 'POST', '/api/questions', { title: 'Negate main?' });
    const view = (await call(ana, 'GET', `/api/events/${stl.id}`)).json;
    expect(view.plan.rows.map((r: any) => r.name)).toEqual(['Izzet']);
    expect(view.lists).toMatchObject([{ pilot: 'Sam', deck: 'Izzet', version: 'v1', final: { current: true, version: 'v1' } }]);
    expect(view.questions.map((q: any) => q.title)).toEqual(['Negate main?']);
    const res = (await call(ana, 'PATCH', `/api/events/${stl.id}`, { results: [{ player: 'Sam', record: '7-2', finish: 'Day 2', notes: '' }, { player: '' }], takeaways: 'Lock lists earlier.' })).json;
    expect(res.results).toEqual([{ player: 'Sam', record: '7-2', finish: 'Day 2', notes: '' }]);
  });
});

describe('event cross-links', () => {
  it('starts a pilot list as an event variant, marks it final and shows it on the deck', async () => {
    vi.setSystemTime(new Date('2027-01-05T12:00:00Z'));
    const stl = (await call(sam, 'POST', '/api/events', { name: 'SCG CON St. Louis', start: '2027-01-22', end: '2027-01-24', kind: 'national', format: 'standard', going: true })).json;
    const made = (await call(sam, 'POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet, kind: 'ours' })).json;
    expect((await call(null, 'POST', `/api/events/${stl.id}/lists`, { deckVersionId: made.version.id })).status).toBe(401);
    const v = (await call(ana, 'POST', `/api/events/${stl.id}/lists`, { deckVersionId: made.version.id })).json;
    expect(v).toMatchObject({ variant: 'St. Louis · Ana', number: 2, parentId: made.version.id, eventId: stl.id, createdBy: 'Ana' });
    expect((await call(ana, 'POST', `/api/events/${stl.id}/lists`, { deckVersionId: made.version.id })).status).toBe(409);

    let lists = (await call(sam, 'GET', `/api/events/${stl.id}`)).json.lists;
    expect(lists).toMatchObject([{ pilot: 'Ana', deck: 'Izzet', variant: 'St. Louis · Ana', versionId: v.id, version: 'St. Louis · Ana · v2' }]);
    expect(lists[0].final).toBeUndefined();
    const f = (await call(ana, 'POST', '/api/packets', { event: stl.name, eventId: stl.id, pilot: 'Ana', deckVersionId: v.id })).json;
    lists = (await call(sam, 'GET', `/api/events/${stl.id}`)).json.lists;
    expect(lists[0].final).toMatchObject({ id: f.id, current: true });

    const deck = (await call(sam, 'GET', `/api/decks/${made.deck.id}`)).json;
    expect(deck.finals).toEqual([{ id: f.id, versionId: v.id, event: stl.name, eventId: stl.id, pilot: 'Ana' }]);
    const evs = (await call(sam, 'GET', `/api/decks/${made.deck.id}/events`)).json;
    expect(evs.upcoming).toMatchObject([{ id: stl.id, lists: [{ pilot: 'Ana', versionId: v.id }] }]);
    expect(evs.past).toEqual([]);

    // A question can name the event it is needed for; the event page lists those first.
    await call(sam, 'POST', '/api/questions', { title: 'Other question', pChange: 0.9 });
    const q = (await call(sam, 'POST', '/api/questions', { title: 'Negate main?', eventId: stl.id })).json;
    expect(q.eventId).toBe(stl.id);
    expect((await call(sam, 'GET', `/api/events/${stl.id}`)).json.questions.map((x: any) => [x.title, x.forEvent])).toEqual([['Negate main?', true], ['Other question', false]]);
    expect((await call(sam, 'PATCH', `/api/questions/${q.id}`, { eventId: 'nope' })).status).toBe(400);
  });

  it('refuses a list from another format', async () => {
    const e = (await call(sam, 'POST', '/api/events', { name: 'Louisville', start: '2027-04-16', kind: 'national', format: 'pioneer' })).json;
    const made = (await call(sam, 'POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet })).json;
    expect((await call(sam, 'POST', `/api/events/${e.id}/lists`, { deckVersionId: made.version.id })).json.error).toContain('Pioneer');
  });
});

describe('reading a link or screenshot', () => {
  it('turns a page into a draft, flags a duplicate and records the cost', async () => {
    await call(ana, 'POST', '/api/events', { name: 'RCQ', start: '2027-01-17', kind: 'local', place: 'Newington, CT' });
    const r = await call(ana, 'POST', '/api/events/read', { url: 'https://store.example/rcq' });
    expect(r.status).toBe(200);
    expect(r.json.draft).toMatchObject({ name: 'January RCQ', start: '2027-01-17', end: '', kind: 'local', format: 'pioneer', link: 'https://store.example/rcq' });
    expect(r.json.similar).toHaveLength(1);
    const params = sent[0];
    expect(params).toMatchObject({ model: 'claude-opus-5-5', output_config: { effort: 'low', format: { type: 'json_schema' } }, fallbacks: 'default' });
    const text = params.messages[0].content[0].text as string;
    expect(text).toContain('January RCQ');
    expect(text).not.toContain('alert(1)');
    const reads = store.all<any>('eventReads');
    expect(reads).toMatchObject([{ player: 'Ana', source: 'link', ok: true }]);
    expect(reads[0].cost).toBeCloseTo((2000 * 4 + 300 * 20) / 1e6);
  });

  it('reads a pasted screenshot and drops fields the model made up', async () => {
    reply = { ...reply, start: 'Jan 17', kind: 'store', format: 'vintage' };
    const r = await call(ana, 'POST', '/api/events/read', { image: 'data:image/png;base64,iVBORw0KGgo=' });
    expect(r.json.draft).toMatchObject({ start: '', kind: '', format: '' });
    expect(sent[0].messages[0].content[0]).toMatchObject({ type: 'image', source: { type: 'base64', media_type: 'image/png' } });
    expect((await call(ana, 'POST', '/api/events/read', { image: 'data:text/html;base64,PGh0bWw+' })).status).toBe(400);
  });

  it('stops at the daily and monthly limits, and when turned off', async () => {
    expect((await call(ana, 'PUT', '/api/admin/events-reading', { perPersonDaily: 1 })).status).toBe(403);
    await call(sam, 'PUT', '/api/admin/events-reading', { perPersonDaily: 1, monthlyCap: 5 });
    expect((await call(ana, 'POST', '/api/events/read', { url: 'https://store.example/a' })).status).toBe(200);
    expect((await call(ana, 'POST', '/api/events/read', { url: 'https://store.example/a' })).status).toBe(429);
    expect((await call(ana, 'GET', '/api/events-reading')).json).toMatchObject({ available: true, on: true, left: 0 });
    await call(sam, 'PUT', '/api/admin/events-reading', { monthlyCap: 0.01 });
    expect((await call(sam, 'POST', '/api/events/read', { url: 'https://store.example/a' })).status).toBe(429);
    const admin = (await call(sam, 'GET', '/api/events-reading')).json;
    expect(admin).toMatchObject({ capReached: true, month: { reads: 1, byPlayer: { Ana: 1 } } });
    await call(sam, 'PUT', '/api/admin/events-reading', { on: false, monthlyCap: 5, perPersonDaily: 10 });
    expect((await call(sam, 'POST', '/api/events/read', { url: 'https://store.example/a' })).status).toBe(503);
  });

  it('is off without a key', async () => {
    app = createApp({ store, cards, teamPassword: 'team-secret', auth: { publicUrl: 'https://ws.test' } });
    expect((await call(ana, 'GET', '/api/events-reading')).json.available).toBe(false);
    expect((await call(ana, 'POST', '/api/events/read', { url: 'https://store.example/a' })).status).toBe(503);
  });

  it('refuses private addresses and keeps structured data from pages', () => {
    for (const ip of ['127.0.0.1', '10.1.2.3', '172.20.0.1', '192.168.1.1', '169.254.169.254', '100.64.0.1', '::1', 'fd00::1', '::ffff:10.0.0.1']) expect(privateAddress(ip)).toBe(true);
    for (const ip of ['8.8.8.8', '151.101.1.1', '2606:4700::1111']) expect(privateAddress(ip)).toBe(false);
    const t = pageText('<title>RCQ</title><meta property="og:description" content="Pioneer RCQ"><script type="application/ld+json">{"@type":"Event","startDate":"2027-01-17"}</script><p>Hi</p>');
    expect(t).toContain('Pioneer RCQ');
    expect(t).toContain('"startDate":"2027-01-17"');
  });
});
