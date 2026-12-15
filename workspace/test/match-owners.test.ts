import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

type App = ReturnType<typeof createApp>;
function browser(app: App) {
  const jar = new Map<string, string>();
  return async (method: string, path: string, body?: unknown) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://ws.test${path}`, {
      method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) { const [k, v] = sc.split(';')[0].split('='); if (v) jar.set(k, v); else jar.delete(k); }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}

describe('who can change a match', () => {
  it('lets the logger, the players and admins change a match, and nobody else', async () => {
    const store = new Store(':memory:');
    const app = createApp({ store, cards, teamPassword: 'team-secret' });
    const dave = browser(app), sam = browser(app), kim = browser(app);
    await dave('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' }); // first profile is admin
    await sam('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
    await kim('POST', '/api/auth/signup', { name: 'Kim', password: 'long enough', invite: 'team-secret' });

    const ours = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const session = (await sam('POST', '/api/sessions', { title: 'Test', mode: 'controlled' })).json;
    const logged = await sam('POST', '/api/matches', { sessionId: session.id, aVersionId: ours.version.id, bDeck: 'Golgari', games: [{ winner: 'a', aOnPlay: true }] });
    expect(logged.status).toBe(201);
    const id = logged.json.id;
    expect(logged.json.createdBy).toBe('Sam');

    // An engine match between Kim and Dave, which nobody logged by hand.
    const engine = { ...logged.json, id: 'engine-1', createdBy: undefined, source: 'engine', aPlayer: 'kim', bPlayer: 'Dave' };
    store.put('matches', engine);

    const rows = async (as: ReturnType<typeof browser>) => Object.fromEntries((await as('GET', `/api/sessions/${session.id}`)).json.matches.map((m: any) => [m.id, m.canChange]));
    expect(await rows(sam)).toEqual({ [id]: true, 'engine-1': false });
    expect(await rows(kim)).toEqual({ [id]: false, 'engine-1': true });
    expect(await rows(dave)).toEqual({ [id]: true, 'engine-1': true });

    // Someone else can't uncount, edit or delete it.
    expect((await kim('PATCH', `/api/matches/${id}`, { modeOverride: 'exploration' })).status).toBe(403);
    expect((await kim('PATCH', `/api/matches/${id}`, { notes: 'mine now' })).status).toBe(403);
    expect((await kim('DELETE', `/api/matches/${id}`)).status).toBe(403);
    expect(store.get<any>('matches', id).notes).toBe('');
    expect(store.get<any>('matches', id).modeOverride).toBeUndefined();

    // A player in the engine match can; the logger can; an admin can.
    expect((await kim('PATCH', '/api/matches/engine-1', { modeOverride: 'exploration' })).status).toBe(200);
    expect((await sam('PATCH', '/api/matches/engine-1', { notes: 'x' })).status).toBe(403);
    expect((await sam('PATCH', `/api/matches/${id}`, { notes: 'good games' })).status).toBe(200);
    expect((await dave('DELETE', `/api/matches/${id}`)).status).toBe(200);
    expect(store.get('matches', id)).toBeUndefined();
  });

  it('lets only the session\u2019s players and admins change whether a whole session counts', async () => {
    const store = new Store(':memory:');
    const app = createApp({ store, cards, teamPassword: 'team-secret' });
    const dave = browser(app), sam = browser(app), kim = browser(app), bo = browser(app);
    for (const [b, name] of [[dave, 'Dave'], [sam, 'Sam'], [kim, 'Kim'], [bo, 'Bo']] as const) await b('POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' });
    const ours = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const made = (await sam('POST', '/api/sessions', { title: 'Test', mode: 'controlled' })).json;
    expect(made.createdBy).toBe('Sam');
    // A day session the workspace made, with an engine match between Kim and Dave.
    const day = (await sam('POST', '/api/sessions', { title: 'Team games', mode: 'counted' })).json;
    store.put('sessions', { ...store.get<any>('sessions', day.id), createdBy: undefined });
    store.put('matches', { id: 'm1', sessionId: day.id, aVersionId: ours.version.id, bDeckId: ours.deck.id, format: 'standard', aPlayer: 'Kim', bPlayer: 'Dave', games: [{ number: 1, winner: 'a', aOnPlay: true }], complete: true, source: 'engine', notes: '', tags: [], createdAt: new Date().toISOString() });

    const can = async (as: ReturnType<typeof browser>, id: string) => (await as('GET', `/api/sessions/${id}`)).json.canSetMode;
    expect([await can(sam, made.id), await can(kim, made.id), await can(dave, made.id)]).toEqual([true, false, true]);
    expect([await can(sam, day.id), await can(kim, day.id), await can(bo, day.id)]).toEqual([false, true, false]);

    expect((await bo('PATCH', `/api/sessions/${day.id}`, { mode: 'exploration' })).status).toBe(403);
    expect((await sam('PATCH', `/api/sessions/${day.id}`, { mode: 'exploration' })).status).toBe(403);
    expect(store.get<any>('sessions', day.id).mode).toBe('counted');
    // Other edits and an unchanged mode are not refused.
    expect((await bo('PATCH', `/api/sessions/${day.id}`, { mode: 'counted', notes: 'x' })).status).toBe(200);
    expect((await kim('PATCH', `/api/sessions/${day.id}`, { mode: 'exploration' })).status).toBe(200);
    expect((await dave('PATCH', `/api/sessions/${made.id}`, { mode: 'exploration' })).status).toBe(200);
    expect((await sam('PATCH', `/api/sessions/${made.id}`, { mode: 'controlled' })).status).toBe(200);
  });

  it('leaves everything open when sign-in is off', async () => {
    const app = createApp({ store: new Store(':memory:'), cards });
    const anyone = browser(app);
    const ours = (await anyone('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const session = (await anyone('POST', '/api/sessions', { title: 'Test', mode: 'controlled' })).json;
    const m = (await anyone('POST', '/api/matches', { sessionId: session.id, aVersionId: ours.version.id, bDeck: 'Golgari', games: [{ winner: 'a', aOnPlay: true }] })).json;
    expect((await anyone('GET', `/api/sessions/${session.id}`)).json.matches[0].canChange).toBe(true);
    expect((await anyone('DELETE', `/api/matches/${m.id}`)).status).toBe(200);
  });
});
