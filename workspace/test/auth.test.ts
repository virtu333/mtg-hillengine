import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { safeNext, spectateTicket, SPECTATE_TICKET_MS } from '../server/auth.ts';
import { cards } from './fixtures.ts';

type App = ReturnType<typeof createApp>;

/** A tiny browser: keeps cookies per host and follows nothing. */
function browser(app: App, host = 'ws.test') {
  const jar = new Map<string, string>();
  const req = async (method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://${host}${path}`, {
      method,
      headers: { host, 'content-type': 'application/json', ...(cookie ? { cookie } : {}), ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (/max-age=0/i.test(sc) || v === '') jar.delete(k); else jar.set(k, v);
    }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json, location: res.headers.get('location') ?? '' };
  };
  return { req, jar };
}

const make = (extra: Parameters<typeof createApp>[0]['auth'] = {}, teamPassword: string | null = 'team-secret') =>
  createApp({ store: new Store(':memory:'), cards, teamPassword: teamPassword ?? undefined, auth: extra });

describe('profiles', () => {
  it('signs up with the team password, signs in, and keeps the team password working', async () => {
    const app = make();
    const b = browser(app);
    expect((await b.req('GET', '/api/decks')).status).toBe(401);
    expect((await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'short', invite: 'team-secret' })).status).toBe(400);
    expect((await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'wrong' })).status).toBe(400);
    const s = await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    expect(s.status).toBe(201);
    expect(s.json).toMatchObject({ name: 'Dave', admin: true, password: true });
    expect((await b.req('GET', '/api/decks')).status).toBe(200);
    expect((await b.req('GET', '/api/auth/check')).status).toBe(204);

    await b.req('POST', '/api/auth/logout');
    expect((await b.req('GET', '/api/decks')).status).toBe(401);
    expect((await b.req('POST', '/api/auth/login', { name: 'dave', password: 'nope' })).status).toBe(401);
    expect((await b.req('POST', '/api/auth/login', { name: 'dave', password: 'long enough' })).status).toBe(200);
    expect((await b.req('GET', '/api/auth/me')).json.name).toBe('Dave');

    // Old clients and scripts with the team password still get in.
    const legacy = await app.request('/api/decks', { headers: { authorization: 'Bearer team-secret' } });
    expect(legacy.status).toBe(200);
  });

  it('lets the team password read and send results, and nothing else', async () => {
    const app = make({ adminToken: 'admin-secret' });
    const as = (token: string) => (method: string, path: string, body?: unknown) =>
      app.request(path, { method, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
    const team = as('team-secret'), admin = as('admin-secret');
    expect((await team('GET', '/api/decks')).status).toBe(200);
    expect(await (await team('GET', '/api/auth/me')).json()).toEqual({ service: true, admin: false });
    // Writes other than results are refused, and so are admin routes.
    expect((await team('POST', '/api/decks', { name: 'Izzet', text: '4 Opt' })).status).toBe(403);
    expect((await team('POST', '/api/players', { name: 'Rae' })).status).toBe(403);
    expect((await team('GET', '/api/auth/invites')).status).toBe(401); // needs a profile
    expect((await team('GET', '/api/export/decisions.jsonl')).status).toBe(403);
    expect((await team('GET', '/api/admin/backup')).status).toBe(403);
    // Results go in (here a record that fails validation: past the gate, refused by the endpoint).
    expect((await team('POST', '/api/ingest/match', {})).status).toBe(400);
    expect((await team('POST', '/api/ingest/sim', {})).status).toBe(400);
    // The admin token can do what the team password used to.
    expect((await admin('POST', '/api/players', { name: 'Rae' })).status).toBe(201);
    expect(await (await admin('GET', '/api/auth/me')).json()).toEqual({ legacy: true, admin: true });
    expect((await as('wrong')('GET', '/api/decks')).status).toBe(401);
  });

  it('marks cookies Secure only over https when set to auto', async () => {
    const app = createApp({ store: new Store(':memory:'), cards, auth: { secureCookies: 'auto', publicUrl: 'https://ws.example' } });
    const signup = (url: string, headers: Record<string, string> = {}) =>
      app.request(url, { method: 'POST', headers: { 'content-type': 'application/json', ...headers }, body: JSON.stringify({ name: `P${Math.random().toString(36).slice(2, 8)}`, password: 'long enough', invite: 'x' }) });
    const first = await signup('http://localhost:8787/api/auth/signup');
    expect(first.status).toBe(201);
    expect(first.headers.get('set-cookie')).not.toMatch(/Secure/);
    const b = await signup('http://ws.internal/api/auth/signup', { 'x-forwarded-proto': 'https' });
    expect(b.status).toBe(400); // closed after the first profile: no invite code
    const db = new Store(':memory:');
    const open = createApp({ store: db, cards, auth: { secureCookies: 'auto' } });
    const viaProxy = await open.request('http://ws.internal/api/auth/signup', { method: 'POST', headers: { 'content-type': 'application/json', 'x-forwarded-proto': 'https' }, body: JSON.stringify({ name: 'Ana', password: 'long enough' }) });
    expect(viaProxy.headers.get('set-cookie')).toMatch(/Secure/);
    const open2 = createApp({ store: new Store(':memory:'), cards, auth: { secureCookies: 'auto' } });
    const plain = await open2.request('http://192.168.1.5:8787/api/auth/signup', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Ana', password: 'long enough' }) });
    expect(plain.headers.get('set-cookie')).not.toMatch(/Secure/);
    const open3 = createApp({ store: new Store(':memory:'), cards, auth: { secureCookies: 'auto', publicUrl: 'https://ws.example' } });
    const behindHttpsUrl = await open3.request('http://ws.example/api/auth/signup', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Ana', password: 'long enough' }) });
    expect(behindHttpsUrl.headers.get('set-cookie')).toMatch(/Secure/);
  });

  it('never sends password hashes out with players', async () => {
    const app = make();
    const b = browser(app);
    await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const ps = (await b.req('GET', '/api/players')).json;
    expect(ps).toEqual([expect.objectContaining({ name: 'Dave', profile: true })]);
    expect(JSON.stringify(ps)).not.toContain('scrypt');
  });

  it('lets anyone join with an invite until it expires or is revoked', async () => {
    const app = make();
    const admin = browser(app);
    await admin.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const inv = (await admin.req('POST', '/api/auth/invites')).json;
    const week = Date.parse(inv.expiresAt) - Date.now();
    expect(week).toBeGreaterThan(6.9 * 864e5);
    expect(week).toBeLessThan(7.1 * 864e5);
    const sam = browser(app);
    expect((await sam.req('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: inv.id.toLowerCase() })).status).toBe(201);
    const kim = browser(app);
    expect((await kim.req('POST', '/api/auth/signup', { name: 'Kim', password: 'long enough', invite: inv.id })).status).toBe(201);
    expect((await admin.req('GET', '/api/auth/invites')).json).toEqual([expect.objectContaining({ id: inv.id, joined: ['Sam', 'Kim'] })]);
    // Names are unique, case aside.
    expect((await browser(app).req('POST', '/api/auth/signup', { name: 'SAM', password: 'long enough', invite: inv.id })).status).toBe(409);
    await admin.req('DELETE', `/api/auth/invites/${inv.id}`);
    expect((await browser(app).req('POST', '/api/auth/signup', { name: 'Lee', password: 'long enough', invite: inv.id })).status).toBe(400);
  });

  it('lets players make 3-day invites and manage only their own', async () => {
    const app = make();
    const admin = browser(app);
    await admin.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const adminCode = (await admin.req('POST', '/api/auth/invites')).json.id;
    const sam = browser(app);
    await sam.req('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
    const made = await sam.req('POST', '/api/auth/invites?days=30');
    expect(made.status).toBe(201);
    expect(Math.round((Date.parse(made.json.expiresAt) - Date.now()) / 864e5)).toBe(3);
    expect((await sam.req('GET', '/api/auth/invites')).json.map((i: any) => i.id)).toEqual([made.json.id]);
    expect((await sam.req('DELETE', `/api/auth/invites/${adminCode}`)).status).toBe(403);
    expect((await browser(app).req('POST', '/api/auth/signup', { name: 'Kim', password: 'long enough', invite: made.json.id })).status).toBe(201);
    expect((await admin.req('GET', '/api/auth/invites')).json).toHaveLength(2);
    expect((await admin.req('DELETE', `/api/auth/invites/${made.json.id}`)).status).toBe(200);
    expect((await sam.req('GET', '/api/auth/invites')).json).toEqual([]);
    expect((await browser(app).req('POST', '/api/auth/invites')).status).toBe(401);
  });

  it('lets admins pick how long an invite lasts', async () => {
    const app = make();
    const admin = browser(app);
    await admin.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const days = async (q: string) => (Date.parse((await admin.req('POST', `/api/auth/invites?days=${q}`)).json.expiresAt) - Date.now()) / 864e5;
    expect(Math.round(await days('1'))).toBe(1);
    expect(Math.round(await days('30'))).toBe(30);
    expect(Math.round(await days('9999'))).toBe(90);
    expect(Math.round(await days('nope'))).toBe(7);
  });

  it('refuses old single-use codes that were spent, and expired codes', async () => {
    const store = new Store(':memory:');
    const app = createApp({ store, cards, teamPassword: 'team-secret', auth: {} });
    await browser(app).req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const later = new Date(Date.now() + 864e5).toISOString();
    store.put('invites', { id: 'SPENTOLD', createdBy: 'Dave', createdAt: later, expiresAt: later, usedBy: 'Ann', usedAt: later });
    store.put('invites', { id: 'EXPIRED1', createdBy: 'Dave', createdAt: later, expiresAt: new Date(Date.now() - 1000).toISOString() });
    for (const invite of ['SPENTOLD', 'EXPIRED1']) expect((await browser(app).req('POST', '/api/auth/signup', { name: 'Lee', password: 'long enough', invite })).status).toBe(400);
  });

  it('lets two sign-ups at once both use one invite', async () => {
    const app = make();
    const admin = browser(app);
    await admin.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const code = (await admin.req('POST', '/api/auth/invites')).json.id;
    const [a, b] = await Promise.all(['Ann', 'Bob'].map((name) => browser(app).req('POST', '/api/auth/signup', { name, password: 'long enough', invite: code })));
    expect([a.status, b.status]).toEqual([201, 201]);
    expect((await admin.req('GET', '/api/auth/invites')).json[0].joined.sort()).toEqual(['Ann', 'Bob']);
  });

  it('ends other sessions when the password changes', async () => {
    const app = make();
    const one = browser(app), two = browser(app);
    await one.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    await two.req('POST', '/api/auth/login', { name: 'Dave', password: 'long enough' });
    expect((await one.req('POST', '/api/auth/me/password', { current: 'long enough', password: 'another one' })).status).toBe(200);
    expect((await one.req('GET', '/api/auth/me')).status).toBe(200);
    expect((await two.req('GET', '/api/auth/me')).status).toBe(401);
  });

  it('claims a player who already has matches, so their record carries over', async () => {
    const app = make({ adminToken: 'admin-secret' });
    const legacy = { authorization: 'Bearer admin-secret' };
    const created = await app.request('/api/players', { method: 'POST', headers: { ...legacy, 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Rae' }) });
    const id = (await created.json()).id;
    const b = browser(app);
    const s = await b.req('POST', '/api/auth/signup', { name: 'rae', password: 'long enough', invite: 'team-secret' });
    expect(s.json.id).toBe(id);
  });

  it('disables a profile and ends its sessions', async () => {
    const app = make();
    const admin = browser(app);
    await admin.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const sam = browser(app);
    const s = await sam.req('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
    expect((await admin.req('PATCH', `/api/auth/accounts/${s.json.id}`, { disabled: true })).status).toBe(200);
    expect((await sam.req('GET', '/api/decks')).status).toBe(401);
    expect((await sam.req('POST', '/api/auth/login', { name: 'Sam', password: 'long enough' })).status).toBe(401);
  });

  it('saves stops on the profile', async () => {
    const app = make();
    const b = browser(app);
    await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    expect((await b.req('PUT', '/api/auth/me/prefs', { stops: [{ phase: 'Upkeep' }] })).status).toBe(400);
    const stops = [{ phase: 'Upkeep', scope: 'OpponentsTurns' }];
    expect((await b.req('PUT', '/api/auth/me/prefs', { stops })).json).toEqual({ stops });
    expect((await b.req('GET', '/api/auth/me')).json.prefs).toEqual({ stops });
  });

  it('refuses cross-site writes made with the cookie', async () => {
    const app = make();
    const b = browser(app);
    await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    expect((await b.req('POST', '/api/players', { name: 'X' }, { origin: 'https://evil.test' })).status).toBe(403);
    expect((await b.req('POST', '/api/players', { name: 'X' }, { origin: 'http://ws.test' })).status).toBe(201);
  });

  it('stays open without a team password until the first profile exists', async () => {
    const app = make({}, null);
    const b = browser(app);
    expect((await b.req('GET', '/api/decks')).status).toBe(200);
    expect((await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough' })).status).toBe(201);
    const other = browser(app);
    expect((await other.req('GET', '/api/decks')).status).toBe(401);
    expect((await other.req('POST', '/api/auth/signup', { name: 'Eve', password: 'long enough' })).status).toBe(400);
  });
});

describe('game client hand-off', () => {
  it('passes a sign-in from the workspace to the game host with a one-time ticket', async () => {
    const app = make({ gameUrl: 'https://game.test', publicUrl: 'https://ws.test' });
    const ws = browser(app, 'ws.test');
    const game = browser(app, 'game.test');
    expect((await game.req('GET', '/api/auth/check')).status).toBe(401);

    // nginx on the game host sends a signed-out visitor here.
    const start = await game.req('GET', '/api/auth/sso/start', undefined, { 'x-original-uri': '/game/42?x=1' });
    const toWs = new URL(start.location);
    expect(toWs.origin).toBe('https://ws.test');
    expect(toWs.searchParams.get('next')).toBe('/game/42?x=1');
    const wsPath = toWs.pathname + toWs.search;

    const out = await ws.req('GET', wsPath);
    expect(out.location).toBe(`/?next=${encodeURIComponent(wsPath)}`);

    await ws.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const hop = await ws.req('GET', wsPath);
    const url = new URL(hop.location);
    expect(url.origin).toBe('https://game.test');
    // A ticket only works in the browser that started the hand-off.
    const other = browser(app, 'game.test');
    expect((await other.req('GET', url.pathname + url.search)).status).toBe(400);
  });

  it('tells the game client where the workspace is, so leaving a game goes back there', async () => {
    const app = make({ gameUrl: 'https://game.test', publicUrl: 'https://ws.test/' });
    const ws = browser(app, 'ws.test');
    await ws.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    expect((await ws.req('GET', '/api/auth/me')).json.workspace).toBe('https://ws.test');
  });

  it('redeems the ticket in the browser that asked, once, with a game-only session', async () => {
    const app = make({ gameUrl: 'https://game.test', publicUrl: 'https://ws.test' });
    const ws = browser(app, 'ws.test');
    const game = browser(app, 'game.test');
    await ws.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const start = await game.req('GET', '/api/auth/sso/start', undefined, { 'x-original-uri': '/game/42' });
    const toWs = new URL(start.location);
    const hop = new URL((await ws.req('GET', toWs.pathname + toWs.search)).location);
    const back = await game.req('GET', hop.pathname + hop.search);
    expect(back.location).toBe('/game/42');
    expect((await game.req('GET', '/api/auth/check')).status).toBe(204);
    expect((await game.req('GET', '/api/auth/me')).json.name).toBe('Dave');
    expect((await game.req('PUT', '/api/auth/me/prefs', { stops: [] })).status).toBe(200);
    // The game-domain session can't do anything else.
    expect((await game.req('POST', '/api/auth/invites')).status).toBe(401);
    expect((await game.req('GET', '/api/decks')).status).toBe(401);
    expect((await game.req('GET', hop.pathname + hop.search)).status).toBe(400);
  });

  it('gives only a signed-in profile a ticket to watch a game', async () => {
    const app = make({ gameUrl: 'https://game.test', publicUrl: 'https://ws.test', spectateKey: 'spectate-test-key' });
    const ws = browser(app, 'ws.test');
    const game = browser(app, 'game.test');
    expect((await game.req('GET', '/api/auth/spectate-ticket?game=ABC123')).status).toBe(401);
    // The team password is not a profile.
    const legacy = await app.request('/api/auth/spectate-ticket?game=ABC123', { headers: { authorization: 'Bearer team-secret' } });
    expect(legacy.status).toBe(401);

    await ws.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const start = await game.req('GET', '/api/auth/sso/start', undefined, { 'x-original-uri': '/' });
    const toWs = new URL(start.location);
    const hop = new URL((await ws.req('GET', toWs.pathname + toWs.search)).location);
    await game.req('GET', hop.pathname + hop.search);

    expect((await game.req('GET', '/api/auth/spectate-ticket?game=a/b')).status).toBe(400);
    const before = Date.now();
    const reply = await game.req('GET', '/api/auth/spectate-ticket?game=ABC123');
    expect(reply.status).toBe(200);
    const [version, expiry, , name] = reply.json.ticket.split('.');
    expect([version, name]).toEqual(['v1', 'Dave']);
    expect(Number(expiry)).toBeGreaterThanOrEqual(before + SPECTATE_TICKET_MS);
    expect(Number(expiry)).toBeLessThanOrEqual(Date.now() + SPECTATE_TICKET_MS);
    expect(reply.json.ticket).toBe(spectateTicket('spectate-test-key', 'ABC123', 'Dave', Number(expiry)));
  });

  it('has no tickets to give without the game server key', async () => {
    const app = make();
    const ws = browser(app, 'ws.test');
    await ws.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    expect((await ws.req('GET', '/api/auth/spectate-ticket?game=ABC123')).status).toBe(404);
  });

  it('signs a ticket the way the game server checks it', () => {
    // The same vector is checked in phase-server's spectator_tickets.rs.
    expect(spectateTicket('spectate-test-key', 'ABC123', "Dana O'Neil-2.0", 1_800_000_000_000)).toBe(
      "v1.1800000000000.88fe5377f191a519399543d291f3d14ef809ff38357f332a6e7be7b71d49f238.Dana O'Neil-2.0",
    );
  });

  it('only redirects to paths on the same site', () => {
    expect(safeNext('/a?b=1')).toBe('/a?b=1');
    expect(safeNext('//evil.test')).toBe('/');
    expect(safeNext('/\\evil.test')).toBe('/');
    expect(safeNext('https://evil.test')).toBe('/');
    expect(safeNext(undefined)).toBe('/');
    expect(safeNext('/\t/evil.test')).toBe('/');
  });
});

describe('Discord', () => {
  const discordApi = (user: { id: string; username: string; global_name?: string }, guilds: string[] = []) =>
    (async (url: string | URL | Request) => {
      const u = String(url);
      if (u.endsWith('/oauth2/token')) return Response.json({ access_token: 'tok' });
      if (u.endsWith('/users/@me')) return Response.json(user);
      if (u.endsWith('/users/@me/guilds')) return Response.json(guilds.map((id) => ({ id })));
      return new Response('no', { status: 404 });
    }) as typeof fetch;

  async function roundTrip(b: ReturnType<typeof browser>, query = '') {
    const start = await b.req('GET', `/api/auth/discord${query}`);
    const state = new URL(start.location).searchParams.get('state');
    return b.req('GET', `/api/auth/discord/callback?code=abc&state=${state}`);
  }

  it('signs up a member of the team server without an invite, then signs them in', async () => {
    const app = make({ discord: { clientId: 'id', clientSecret: 's', guildId: 'g1' }, fetch: discordApi({ id: 'd1', username: 'kim', global_name: 'Kim' }, ['g1']) });
    const b = browser(app);
    const cb = await roundTrip(b, '?next=/%23/decks');
    expect(cb.location).toMatch(/^\/\?signup=discord/);
    const pend = (await b.req('GET', '/api/auth/pending')).json;
    expect(pend).toMatchObject({ name: 'Kim', needsInvite: false });
    expect((await b.req('POST', '/api/auth/signup', { name: 'Kim' })).status).toBe(201);
    await b.req('POST', '/api/auth/logout');
    const again = await roundTrip(b);
    expect(again.location).toBe('/');
    expect((await b.req('GET', '/api/auth/me')).json).toMatchObject({ name: 'Kim', discord: 'Kim', password: false });
  });

  it('asks outsiders for an invite', async () => {
    const app = make({ discord: { clientId: 'id', clientSecret: 's', guildId: 'g1' }, fetch: discordApi({ id: 'd2', username: 'out' }, ['other']) });
    const b = browser(app);
    await roundTrip(b);
    expect((await b.req('GET', '/api/auth/pending')).json.needsInvite).toBe(true);
    expect((await b.req('POST', '/api/auth/signup', { name: 'Out' })).status).toBe(400);
    expect((await b.req('POST', '/api/auth/signup', { name: 'Out', invite: 'team-secret' })).status).toBe(201);
  });

  it('refuses a callback finished in another browser', async () => {
    const app = make({ discord: { clientId: 'id', clientSecret: 's' }, fetch: discordApi({ id: 'd9', username: 'x' }) });
    const attacker = browser(app), victim = browser(app);
    const start = await attacker.req('GET', '/api/auth/discord');
    const state = new URL(start.location).searchParams.get('state');
    const cb = await victim.req('GET', `/api/auth/discord/callback?code=abc&state=${state}`);
    expect(cb.location).toBe('/?error=discord');
  });

  it('links Discord to a password profile', async () => {
    const app = make({ discord: { clientId: 'id', clientSecret: 's' }, fetch: discordApi({ id: 'd3', username: 'dave' }) });
    const b = browser(app);
    await b.req('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    const cb = await roundTrip(b, '?link=1');
    expect(cb.location).toBe('/#/profile');
    expect((await b.req('GET', '/api/auth/me')).json.discord).toBe('dave');
  });
});

describe('player stats', () => {
  it("counts a player's matches from their own side", async () => {
    const app = make({}, null);
    const b = browser(app);
    const { izzet } = await import('./fixtures.ts');
    const ours = (await b.req('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
    const theirs = (await b.req('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', text: izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade') })).json;
    const sess = (await b.req('POST', '/api/sessions', { title: 'T', mode: 'controlled' })).json;
    const g = (winner: string, aOnPlay = true) => ({ winner, aOnPlay });
    await b.req('POST', '/api/matches', { sessionId: sess.id, aVersionId: ours.version.id, bVersionId: theirs.version.id, aPlayer: 'Dave', bPlayer: 'Sam', games: [g('a'), g('a')] });
    await b.req('POST', '/api/matches', { sessionId: sess.id, aVersionId: theirs.version.id, bVersionId: ours.version.id, aPlayer: 'Sam', bPlayer: 'Dave', games: [g('a'), g('b'), g('a')] });
    const dave = (await b.req('POST', '/api/players', { name: 'Dave' })).json;
    const st = (await b.req('GET', `/api/players/${dave.id}/stats`)).json;
    expect(st.matches).toEqual({ w: 1, l: 1, d: 0 });
    expect(st.games).toEqual({ w: 3, l: 2, d: 0 });
    expect(st.byDeck).toEqual([expect.objectContaining({ name: 'Izzet', matches: { w: 1, l: 1, d: 0 } })]);
    expect(st.recent.map((r: any) => r.opponent)).toEqual(['Golgari', 'Golgari']);
  });
});
