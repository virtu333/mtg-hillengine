import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { ApiError } from '../web/api.ts';
import { GuideSaver } from '../web/guideSaver.ts';
import type { GuideBranch } from '../shared/guide.ts';
import { cards, izzet } from './fixtures.ts';

// Problems found in the 2026-12-21 workspace review, walked the way teammates hit them.

type App = ReturnType<typeof createApp>;
function browser(app: App) {
  const jar = new Map<string, string>();
  return async (method: string, url: string, body?: unknown, type = 'application/json') => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://ws.test${url}`, {
      method, headers: { host: 'ws.test', 'content-type': type, ...(cookie ? { cookie } : {}) },
      body: body === undefined ? undefined : body instanceof Uint8Array ? body as BodyInit : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) { const [k, v] = sc.split(';')[0].split('='); if (v) jar.set(k, v); else jar.delete(k); }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}
async function team(...names: string[]) {
  const store = new Store(':memory:');
  const app = createApp({ store, cards, teamPassword: 'team-secret', voiceDir: mkdtempSync(path.join(tmpdir(), 'voice-')) });
  const people = names.map(() => browser(app));
  for (const [i, name] of names.entries()) expect((await people[i]('POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  return { store, app, people };
}

afterEach(() => { vi.useRealTimers(); });

describe('the day is the team\'s day, not UTC\'s', () => {
  it('files one evening of games in one session', async () => {
    const { app, people: [dave] } = await team('Dave');
    for (const [id, startedAt] of [['AAAA-1-aa', '2026-12-18T23:40:00Z'], ['AAAB-1-aa', '2026-12-19T05:20:00Z']]) {
      const res = await app.request('/api/ingest/match', {
        method: 'POST', headers: { 'content-type': 'application/json', authorization: 'Bearer team-secret' },
        body: JSON.stringify({ engine: { name: 'phase-rs', version: '1' }, recordId: id, complete: true, startedAt, seats: [{ player: 'Dave', deck: izzet }, { player: 'Ana', deck: izzet }], games: [{ onPlay: 0, winner: 0 }] }),
      });
      expect(res.status).toBe(201);
    }
    const sessions = (await dave('GET', '/api/sessions')).json;
    expect(sessions.map((s: any) => [s.date, s.matchCount])).toEqual([['2026-12-18', 2]]);
  });

  it('keeps a one-day event current until midnight Pacific', async () => {
    const { people: [dave] } = await team('Dave');
    const e = (await dave('POST', '/api/events', { name: 'RCQ', start: '2026-12-19', kind: 'local', format: 'standard' })).json;
    const listed = async () => (await dave('GET', '/api/events')).json.some((x: any) => x.id === e.id);
    vi.useFakeTimers({ toFake: ['Date'], now: Date.parse('2026-12-20T07:59:00Z') });
    expect(await listed()).toBe(true);
    vi.setSystemTime(Date.parse('2026-12-20T08:01:00Z'));
    expect(await listed()).toBe(false);
  });
});

describe('two people editing one deck', () => {
  it('refuses an edit of an older version, says what changed, and offers a list with both changes', async () => {
    const { people: [sam, kim] } = await team('Sam', 'Kim');
    const made = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const url = `/api/decks/${made.deck.id}/versions`;
    const v1 = made.version.id;
    expect((await sam('POST', url, { text: izzet.replace('4 Opt', '3 Opt').replace('22 Island', '23 Island'), base: v1 })).status).toBe(201);
    const mine = izzet.replace('4 Abrade', '3 Abrade').replace('7 Island', '8 Island');
    const clash = await kim('POST', url, { text: mine, base: v1 });
    expect(clash.status).toBe(409);
    expect(clash.json.conflict).toBe(true);
    expect(clash.json.error).toBe('Sam saved v2 while you were editing v1.');
    expect(clash.json.changes.map((d: any) => [d.name, d.before, d.after, d.zone])).toEqual([['Island', 22, 23, 'main'], ['Opt', 4, 3, 'main']]);

    const saved = await kim('POST', url, { text: clash.json.merged, base: clash.json.latest.id });
    expect(saved.status).toBe(201);
    expect(saved.json.diff.map((d: any) => [d.name, d.after, d.zone])).toEqual([['Island', 8, 'side'], ['Abrade', 3, 'side']]);
    // Saving mine over theirs is still possible, once they have been seen.
    expect((await kim('POST', url, { text: mine, base: saved.json.id })).status).toBe(201);
  });
});

describe('event results', () => {
  it('saves only the rows and fields that changed', async () => {
    const { people: [dave, kim] } = await team('Dave', 'Kim');
    const e = (await dave('POST', '/api/events', { name: 'RCQ', start: '2026-12-19', kind: 'local', format: 'standard' })).json;
    const url = `/api/events/${e.id}`;
    const was = (await dave('PATCH', url, { resultChanges: [{ was: null, now: { player: 'Dave', record: '3-3' } }, { was: null, now: { player: 'Ana', record: '1-2' } }], takeaways: 'Bring removal' })).json.results;
    // Kim saves theirs, and a finish for Dave, while Dave's page is open.
    await kim('PUT', `${url}/result`, { record: '5-2', finish: 'Top 8' });
    await kim('PATCH', url, { resultChanges: [{ was: was[0], now: { ...was[0], finish: 'Day 1' } }] });
    const after = (await dave('PATCH', url, { resultChanges: [{ was: was[0], now: { ...was[0], record: '4-3' } }, { was: was[1], now: null }] })).json;
    expect(after.results.map((r: any) => [r.player, r.record, r.finish])).toEqual([['Dave', '4-3', 'Day 1'], ['Kim', '5-2', 'Top 8']]);
    expect(after.takeaways).toBe('Bring removal');
  });
});

describe('voice recordings', () => {
  it('can be changed only by the people who can change the match', async () => {
    const { store, people: [dave, sam, bo] } = await team('Dave', 'Sam', 'Bo');
    const audio = new Uint8Array([1, 2, 3]);
    const deck = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const note = (await sam('POST', '/api/voice', audio, 'audio/webm')).json;
    // Not on a match yet: Sam's alone. Bo can't take it by saving it with a match of theirs either.
    expect((await bo('DELETE', `/api/voice/${note.id}`)).status).toBe(403);
    const match = (who: typeof sam) => who('POST', '/api/matches', { ladder: true, date: '2026-12-18', aVersionId: deck.version.id, bDeck: 'Golgari', games: [{ winner: 'a', aOnPlay: true }], voiceIds: [note.id] });
    await match(bo);
    expect(store.get<any>('voice', note.id).matchId).toBeUndefined();
    const m = (await match(sam)).json;
    expect(store.get<any>('voice', note.id).matchId).toBe(m.id);

    expect((await bo('DELETE', `/api/voice/${note.id}`)).status).toBe(403);
    expect((await bo('PATCH', `/api/voice/${note.id}`, { game: 2 })).status).toBe(403);
    expect((await bo('POST', `/api/voice?matchId=${m.id}`, audio, 'audio/webm')).status).toBe(403);
    expect((await bo('GET', `/api/voice/${note.id}/audio`)).status).toBe(200);
    expect((await sam('PATCH', `/api/voice/${note.id}`, { game: 1 })).status).toBe(200);
    expect((await dave('DELETE', `/api/voice/${note.id}`)).status).toBe(200);
  });
});

describe('a forgotten password', () => {
  it('is replaced with a one-time link from an admin', async () => {
    const { app, store, people: [dave, sam] } = await team('Dave', 'Sam'); // the first profile is an admin
    const id = (await dave('GET', '/api/auth/accounts')).json.find((a: any) => a.name === 'Sam').id;
    expect((await sam('POST', `/api/auth/accounts/${id}/reset`)).status).toBe(403);
    const link = async () => (await dave('POST', `/api/auth/accounts/${id}/reset`)).json.path.split('/').at(-1) as string;
    const old = await link(), token = await link();
    expect(JSON.stringify(store.all('passwordResets'))).not.toContain(token);
    const phone = browser(app);
    expect((await phone('POST', '/api/auth/reset', { token: old })).status).toBe(400); // replaced by the newer link
    expect((await phone('POST', '/api/auth/reset', { token })).json).toEqual({ name: 'Sam' });
    expect((await phone('POST', '/api/auth/reset', { token, password: 'short' })).status).toBe(400);
    const [a, b] = await Promise.all(['new password 1', 'new password 2'].map((password) => browser(app)('POST', '/api/auth/reset', { token, password })));
    expect([a.status, b.status].sort()).toEqual([200, 400]);
    expect((await sam('GET', '/api/decks')).status).toBe(401); // signed out everywhere
    expect((await phone('POST', '/api/auth/login', { name: 'Sam', password: 'long enough' })).status).toBe(401);
    expect((await phone('POST', '/api/auth/login', { name: 'Sam', password: a.status === 200 ? 'new password 1' : 'new password 2' })).status).toBe(200);
  });

  it('gives no way in once the link is a day old or the profile is turned off', async () => {
    const { people: [dave, sam] } = await team('Dave', 'Sam');
    const id = (await dave('GET', '/api/auth/accounts')).json.find((a: any) => a.name === 'Sam').id;
    const link = async () => (await dave('POST', `/api/auth/accounts/${id}/reset`)).json.path.split('/').at(-1) as string;
    const use = async (token: string) => (await sam('POST', '/api/auth/reset', { token, password: 'another password' })).status;
    const late = await link();
    vi.useFakeTimers({ toFake: ['Date'], now: Date.now() + 25 * 36e5 });
    expect(await use(late)).toBe(400);
    const off = await link();
    await dave('PATCH', `/api/auth/accounts/${id}`, { disabled: true });
    await dave('PATCH', `/api/auth/accounts/${id}`, { disabled: false });
    expect(await use(off)).toBe(400);
  });
});

describe('a profile that is turned off', () => {
  const join = (app: App, name: string, invite: string) => browser(app)('POST', '/api/auth/signup', { name, password: 'long enough', invite });

  it('leaves no working invites behind, also once it is turned on again', async () => {
    const { app, people: [dave, sam] } = await team('Dave', 'Sam');
    const sams = (await sam('POST', '/api/auth/invites')).json.id;
    const daves = (await dave('POST', '/api/auth/invites')).json.id;
    expect((await join(app, 'Kim', sams)).status).toBe(201);
    const id = (await dave('GET', '/api/auth/accounts')).json.find((p: any) => p.name === 'Sam').id;
    expect((await dave('PATCH', `/api/auth/accounts/${id}`, { disabled: true })).status).toBe(200);
    expect((await join(app, 'Sam2', sams)).status).toBe(400);
    expect((await dave('GET', '/api/auth/invites')).json.map((i: any) => i.id)).toEqual([daves]);
    await dave('PATCH', `/api/auth/accounts/${id}`, { disabled: false });
    expect((await join(app, 'Sam2', sams)).status).toBe(400);
    expect((await join(app, 'Lee', daves)).status).toBe(201);
  });

  it('cannot use an invite left from a turn-off before this rule', async () => {
    const { store, app, people: [dave, sam] } = await team('Dave', 'Sam');
    const code = (await sam('POST', '/api/auth/invites')).json.id;
    const p = store.all<any>('players').find((x) => x.name === 'Sam');
    store.put('players', { ...p, disabled: true });
    expect((await join(app, 'Sam2', code)).status).toBe(400);
    expect((await dave('GET', '/api/auth/invites')).json).toEqual([]);
  });

  it('stops a sign-up that was already under way', async () => {
    const { app, people: [dave, sam] } = await team('Dave', 'Sam');
    const code = (await sam('POST', '/api/auth/invites')).json.id;
    const id = (await dave('GET', '/api/auth/accounts')).json.find((p: any) => p.name === 'Sam').id;
    const [joined, off] = await Promise.all([join(app, 'Sam2', code), dave('PATCH', `/api/auth/accounts/${id}`, { disabled: true })]);
    expect([joined.status, off.status]).toEqual([400, 200]);
  });
});

describe('saving a sideboard guide', () => {
  /** A guide on the real server, reached through a link that can be slow, down, or lose the answer. */
  async function setup() {
    const { people: [sam, kim] } = await team('Sam', 'Kim');
    const deck = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const id = (await sam('POST', '/api/guides', { deckVersionId: deck.version.id })).json.id;
    const url = `/api/guides/${id}`;
    const net: { mode: 'ok' | 'down' | 'lost'; gate?: Promise<void> } = { mode: 'ok' };
    const saver = new GuideSaver(async (body) => {
      await net.gate;
      if (net.mode === 'down') throw new ApiError(502, 'down');
      const r = await sam('PATCH', url, body);
      if (net.mode === 'lost') throw new ApiError(0, 'lost');
      if (r.status !== 200) throw new ApiError(r.status, r.json.error, r.json);
      return r.json;
    }, () => 1e6);
    const branch = saver.loaded((await sam('GET', url)).json.branches)[0];
    const note = async () => (await sam('GET', url)).json.branches.find((b: GuideBranch) => b.id === branch.id)?.note;
    return { saver, net, branch, note, kim, url };
  }

  it('does not clash with its own save when typing goes on while it is sent', async () => {
    const { saver, net, branch, note } = await setup();
    let open = () => {};
    net.gate = new Promise((r) => { open = r; });
    saver.change(branch.id, { ...branch, note: 'Keep removal.' });
    const first = saver.flush();
    saver.change(branch.id, { ...branch, note: 'Keep removal. Trim threats.' });
    const second = saver.flush();
    open();
    await Promise.all([first, second]);
    expect(saver.clash).toBeNull();
    expect(saver.dirty).toBe(false);
    expect(await note()).toBe('Keep removal. Trim threats.');
  });

  it('keeps an edit that could not be sent, also after the editor is opened again', async () => {
    const { saver, net, branch, note } = await setup();
    net.mode = 'down';
    saver.change(branch.id, { ...branch, note: 'Written during a deploy' });
    expect(await saver.flush()).toBe(false);
    expect(saver.problem).toMatchObject({ retrying: true });
    expect(saver.loaded([branch])[0].note).toBe('Written during a deploy');
    net.mode = 'ok';
    expect(await saver.flush()).toBe(true);
    expect(saver.problem).toBeNull();
    expect(await note()).toBe('Written during a deploy');
  });

  it('carries on when the server saved an edit but its answer was lost', async () => {
    const { saver, net, branch, note } = await setup();
    net.mode = 'lost';
    saver.change(branch.id, { ...branch, note: 'One' });
    await saver.flush();
    net.mode = 'ok';
    saver.change(branch.id, { ...branch, note: 'One two' });
    await saver.flush();
    expect(saver.clash).toBeNull();
    expect(await note()).toBe('One two');
  });

  it('still shows a teammate\'s change, and keeps the newest text for "Keep mine"', async () => {
    const { saver, branch, note, kim, url } = await setup();
    expect((await kim('PATCH', url, { branch: { ...branch, note: 'Kim was here' }, base: branch })).status).toBe(200);
    saver.change(branch.id, { ...branch, note: 'Mine' });
    expect(await saver.flush()).toBe(false);
    expect(saver.clash).toMatchObject({ message: 'Kim changed this matchup since you opened it.', theirs: { note: 'Kim was here' } });
    saver.change(branch.id, { ...branch, note: 'Mine, longer' });
    expect(await note()).toBe('Kim was here');
    expect(await saver.settle(true)).toBe(true);
    expect(await note()).toBe('Mine, longer');
  });
});
