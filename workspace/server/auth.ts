/**
 * Player sign-in: name + password, Discord, and the old team password.
 *
 * A profile is a Player with a login. Sessions are random tokens in an HttpOnly
 * cookie; the store keeps only their SHA-256. New profiles need an invite code,
 * the team password, or (when DISCORD_GUILD_ID is set) membership of the team's
 * Discord server. The first profile is an admin.
 *
 * The game client (phase-web) sits on another domain. Its nginx asks
 * /api/auth/check on every request and sends signed-out visitors to
 * /api/auth/sso here, which hands a one-time ticket back to the game's own
 * /api/auth/sso/redeem (proxied to this server), so one sign-in covers both.
 */
import type { Context, Hono, MiddlewareHandler } from 'hono';
import { getCookie, setCookie, deleteCookie } from 'hono/cookie';
import { createHash, createHmac, randomBytes, scrypt as scryptCb, timingSafeEqual } from 'node:crypto';
import { promisify } from 'node:util';
import type { Player, PlayerPrefs } from '../shared/model.ts';
import type { Store } from './store.ts';

declare module 'hono' {
  interface ContextVariableMap {
    player?: Player;
    /** The admin token (ADMIN_TOKEN) or the server's own requests: counts as an admin. */
    legacy?: boolean;
    /**
     * The shared team password (Bearer, or Basic from the game site). It may read and send
     * results (POST /api/ingest/*), nothing else: no edits, no admin routes.
     */
    service?: boolean;
    /**
     * The game server's own key (PHASE_SERVER_TOKEN), when one is set apart from the team password.
     * Phase match records and decision logs then come only with it.
     */
    gameServer?: boolean;
  }
}

export interface DiscordConfig { clientId: string; clientSecret: string; guildId?: string }

export interface AuthOptions {
  store: Store;
  teamPassword?: string;
  discord?: DiscordConfig;
  /** This server's public origin, e.g. https://workspace.example. Derived from the request when unset. */
  publicUrl?: string;
  /** The game client's public origin. Enables the game sign-in hand-off. */
  gameUrl?: string;
  /**
   * Mark cookies Secure. 'auto' (what the server uses): when the request came over https, by the
   * proxy's X-Forwarded-Proto or the URL, or else when PUBLIC_URL is https. So `npm start` on
   * plain http still signs in.
   */
  secureCookies?: boolean | 'auto';
  fetch?: typeof fetch;
  /** A per-process secret for the server's own requests (start-up seeding). Never leaves the process. */
  internalToken?: string;
  /** The game server's PHASE_WORKSPACE_TOKEN. Signs the tickets a signed-in profile spectates with. */
  spectateKey?: string;
  /** A bearer token with admin rights, for scripts that export or administer (ADMIN_TOKEN). Off when unset. */
  adminToken?: string;
  /**
   * The game server's own bearer key (PHASE_SERVER_TOKEN), when it is not the team password. It may
   * do what the team password may (read, send results), and it alone files Phase matches and logs.
   */
  gameServerToken?: string;
}

/** What the team password may write: engine, simulator and outside results. */
export const SERVICE_WRITES = /^\/api\/ingest\/(match|decisions|sim|outside)$/;

export interface Session { id: string; playerId: string; createdAt: string; expiresAt: string; via?: 'game' }
/** A code anyone can join with until it expires or an admin revokes it. `joined` lists who used it. `usedBy` marks an old single-use code that was spent. */
export interface Invite { id: string; createdBy: string; createdAt: string; expiresAt: string; joined?: string[]; usedBy?: string; usedAt?: string }

/** A link an admin sends to someone who forgot their password. Kept by the token's SHA-256, used once. */
interface PasswordReset { id: string; playerId: string; by: string; createdAt: string; expiresAt: string }

const COOKIE = 'cw_session';
const PENDING_COOKIE = 'cw_pending';
const OAUTH_COOKIE = 'cw_oauth';
const SSO_COOKIE = 'cw_sso';
/** What a session made on the game domain may do: the game client needs no more. */
const GAME_ROUTES = new Set(['/api/auth/me', '/api/auth/me/prefs', '/api/auth/check', '/api/auth/logout', '/api/auth/game-notes', '/api/auth/opening-hands', '/api/auth/table-reports', '/api/auth/lobby', '/api/auth/lobby/leave', '/api/auth/spectate-ticket', '/api/auth/replay', '/api/auth/bot-games', '/api/phase/feed']);
/** How long a password reset link an admin made works. */
const RESET_HOURS = 24;
const SESSION_DAYS = 90;
const INVITE_DAYS = 7;
const INVITE_MAX_DAYS = 90;
/** Codes made by players who aren't admins last this long. */
const MEMBER_INVITE_DAYS = 3;
const scrypt = promisify(scryptCb) as (pw: string, salt: Buffer, len: number, opts: object) => Promise<Buffer>;
const sha = (s: string) => createHash('sha256').update(s).digest('hex');
const token = () => randomBytes(32).toString('base64url');
const nowIso = () => new Date().toISOString();
const inDays = (d: number) => new Date(Date.now() + d * 864e5).toISOString();

export const hasLogin = (p: Player) => !!(p.passwordHash || p.discordId);

/** How long a spectator ticket lasts. The game server refuses one that runs longer than ten minutes. */
export const SPECTATE_TICKET_MS = 5 * 60 * 1000;

/**
 * A ticket that lets `name` watch game `game` on the game server until `expiresAt` (ms since the
 * epoch): `v1.<expiry>.<HMAC-SHA256 hex>.<name>`, keyed with the game server's workspace token.
 * The game server checks it the same way (phase-server `spectator_tickets.rs`).
 */
export function spectateTicket(key: string, game: string, name: string, expiresAt: number): string {
  const mac = createHmac('sha256', key).update(`phase-spectate.v1\n${game}\n${expiresAt}\n${name}`).digest('hex');
  return `v1.${expiresAt}.${mac}.${name}`;
}

/** Strip login fields before a player leaves the server. */
export function publicPlayer(p: Player) {
  return { id: p.id, name: p.name, createdAt: p.createdAt, ...(hasLogin(p) ? { profile: true } : {}) };
}

export async function hashPassword(pw: string): Promise<string> {
  const salt = randomBytes(16);
  const hash = await scrypt(pw, salt, 32, { N: 16384, r: 8, p: 1 });
  return `scrypt$16384$8$1$${salt.toString('base64')}$${hash.toString('base64')}`;
}

export async function checkPassword(pw: string, stored: string): Promise<boolean> {
  const [kind, n, r, p, salt, hash] = stored.split('$');
  if (kind !== 'scrypt') return false;
  const want = Buffer.from(hash, 'base64');
  const got = await scrypt(pw, Buffer.from(salt, 'base64'), want.length, { N: Number(n), r: Number(r), p: Number(p) });
  return timingSafeEqual(got, want);
}

function sameSecret(a: string, b: string) {
  const x = Buffer.from(a), y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x, y);
}

/** A path on this site to send someone to after signing in. Anything else becomes "/". */
export function safeNext(next: unknown): string {
  // Browsers drop tabs and newlines from URLs, so "/\t/evil.test" would leave the site.
  return typeof next === 'string' && /^\/(?![/\\])/.test(next) && !/[\x00-\x1f\x7f]/.test(next) ? next : '/';
}

export const NAME_MAX = 20;
export function nameProblem(name: unknown): string | undefined {
  if (typeof name !== 'string' || !name.trim()) return 'Pick a name.';
  const n = name.trim();
  if (n.length > NAME_MAX) return `Names are at most ${NAME_MAX} characters.`;
  if (!/^[\p{L}\p{N}][\p{L}\p{N} _.'-]*$/u.test(n)) return 'Use letters, numbers, spaces, and . _ \' - only.';
}

const DUMMY_HASH = 'scrypt$16384$8$1$AAAAAAAAAAAAAAAAAAAAAA==$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=';

export class AuthError extends Error { constructor(public status: number, message: string) { super(message); } }

/** Mounts /api/auth/* and returns the middleware that guards the rest of /api. */
export function mountAuth(app: Hono, opts: AuthOptions): { guard: MiddlewareHandler; authRequired: () => boolean } {
  const { store, teamPassword, discord, gameUrl } = opts;
  const doFetch = opts.fetch ?? fetch;
  const secureFor = (c: Context): boolean => {
    if (opts.secureCookies !== 'auto') return opts.secureCookies ?? false;
    const proto = c.req.header('x-forwarded-proto')?.split(',')[0].trim().toLowerCase();
    if (proto) return proto === 'https';
    if (new URL(c.req.url).protocol === 'https:') return true;
    return !!opts.publicUrl?.startsWith('https://') && !/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/.test(c.req.url);
  };
  const players = () => store.all<Player>('players');
  const byName = (name: string) => players().find((p) => p.name.toLowerCase() === name.trim().toLowerCase());
  const authRequired = () => !!teamPassword || !!opts.adminToken || !!opts.gameServerToken || players().some(hasLogin);

  // Short-lived things live in memory: a restart only cancels a sign-in in progress.
  const oauthStates = new Map<string, { next: string; linkTo?: string; exp: number }>();
  const tickets = new Map<string, { playerId: string; nonce: string; exp: number }>();
  const pending = new Map<string, { discordId: string; discordName: string; suggested: string; inGuild: boolean; next: string; exp: number }>();
  const failures = new Map<string, { n: number; until: number }>();
  const sweep = () => {
    const t = Date.now();
    for (const m of [oauthStates, tickets, pending] as Map<string, { exp: number }>[]) for (const [k, v] of m) if (v.exp < t) m.delete(k);
    for (const [k, v] of failures) if (v.until < t) failures.delete(k);
  };

  const cookieOpts = (c: Context) => ({ httpOnly: true, secure: secureFor(c), sameSite: 'Lax' as const, path: '/' });

  function startSession(c: Context, player: Player, via?: 'game') {
    const t = token();
    store.put<Session>('authSessions', { id: sha(t), playerId: player.id, createdAt: nowIso(), expiresAt: inDays(SESSION_DAYS), ...(via ? { via } : {}) });
    setCookie(c, COOKIE, t, { ...cookieOpts(c), maxAge: SESSION_DAYS * 86400 });
  }

  function sessionPlayer(c: Context): { player: Player; session: Session } | undefined {
    const t = getCookie(c, COOKIE);
    if (!t) return;
    const s = store.get<Session>('authSessions', sha(t));
    if (!s) return;
    if (s.expiresAt < nowIso()) { store.delete('authSessions', s.id); return; }
    if (s.via === 'game' && !GAME_ROUTES.has(c.req.path)) return;
    const p = store.get<Player>('players', s.playerId);
    if (!p || p.disabled || !hasLogin(p)) return;
    return { player: p, session: s };
  }

  function endSessionsOf(playerId: string, keep?: string) {
    for (const s of store.all<Session>('authSessions')) if (s.playerId === playerId && s.id !== keep) store.delete('authSessions', s.id);
  }

  function endResetsOf(playerId: string) {
    for (const r of store.all<PasswordReset>('passwordResets')) if (r.playerId === playerId || r.expiresAt < nowIso()) store.delete('passwordResets', r.id);
  }

  const identify: MiddlewareHandler = async (c, next) => {
    const sp = sessionPlayer(c);
    const bearer = c.req.header('authorization')?.replace(/^Bearer\s+/i, '') ?? '';
    if (sp) c.set('player', sp.player);
    else if (opts.internalToken && sameSecret(bearer, opts.internalToken)) c.set('legacy', true);
    else if (opts.adminToken && bearer && sameSecret(bearer, opts.adminToken)) c.set('legacy', true);
    else if (opts.gameServerToken && bearer && sameSecret(bearer, opts.gameServerToken)) { c.set('service', true); c.set('gameServer', true); }
    else if (teamPassword) {
      // Bearer <password> from scripts and the engine; Basic (any user) from the Phase site's
      // old basic auth, whose nginx passes the header through for the team-deck feed.
      const header = c.req.header('authorization') ?? '';
      const basic = /^Basic\s+(.+)$/i.exec(header);
      const decoded = basic ? Buffer.from(basic[1], 'base64').toString() : '';
      const got = basic ? decoded.slice(decoded.indexOf(':') + 1) : header.replace(/^Bearer\s+/i, '');
      if (got && sameSecret(got, teamPassword)) c.set('service', true);
    }
    await next();
  };

  // Cookie-authenticated writes must come from this site (SameSite=Lax already blocks most).
  const sameOrigin: MiddlewareHandler = async (c, next) => {
    const origin = c.req.header('origin');
    if (origin && c.req.method !== 'GET' && c.req.method !== 'HEAD' && c.get('player')) {
      const host = c.req.header('x-forwarded-host') ?? c.req.header('host');
      let ok = false;
      try { ok = new URL(origin).host === host; } catch { /* bad origin */ }
      if (!ok) return c.json({ error: 'Cross-site request refused.' }, 403);
    }
    await next();
  };

  const guard: MiddlewareHandler = async (c, next) => {
    if (authRequired() && !c.get('player') && !c.get('legacy')) {
      if (!c.get('service')) return c.json({ error: 'Sign in required.' }, 401);
      const read = c.req.method === 'GET' || c.req.method === 'HEAD';
      if (!read && !(c.req.method === 'POST' && SERVICE_WRITES.test(c.req.path))) {
        return c.json({ error: 'The team password can only read and send results. Sign in, or use the admin token.' }, 403);
      }
    }
    await next();
  };

  const me = (c: Context) => {
    const p = c.get('player');
    if (!p) throw new AuthError(401, 'Sign in required.');
    return p;
  };
  const admin = (c: Context) => {
    if (c.get('legacy')) return;
    if (!me(c).admin) throw new AuthError(403, 'Admins only.');
  };
  const body = async (c: Context): Promise<any> => {
    try { const b = await c.req.json(); return b && typeof b === 'object' ? b : {}; } catch { throw new AuthError(400, 'Body must be JSON.'); }
  };
  const origin = (c: Context) => {
    if (opts.publicUrl) return opts.publicUrl.replace(/\/$/, '');
    const u = new URL(c.req.url);
    const proto = c.req.header('x-forwarded-proto')?.split(',')[0].trim() ?? u.protocol.replace(':', '');
    const host = c.req.header('x-forwarded-host') ?? c.req.header('host') ?? u.host;
    return `${proto}://${host}`;
  };

  /** An unspent, unexpired code whose maker still has access. */
  const inviteWorks = (i: Invite | undefined): i is Invite => !!i && !i.usedBy && i.expiresAt >= nowIso() && !byName(i.createdBy)?.disabled;

  /** Invite code, the team password, or Discord server membership. Returns the invite to mark used. */
  type Admission = Invite | 'ok' | 'open';
  function admission(code: unknown, inGuild: boolean): Admission {
    if (inGuild) return 'ok';
    // An open workspace (no team password, no profiles yet) lets the first person in.
    if (!teamPassword && !players().some(hasLogin)) return 'open';
    const c = typeof code === 'string' ? code.trim() : '';
    if (!c) throw new AuthError(400, 'Enter an invite code.');
    if (teamPassword && sameSecret(c, teamPassword)) return 'ok';
    const inv = store.get<Invite>('invites', c.toUpperCase());
    if (!inviteWorks(inv)) throw new AuthError(400, 'That invite code is not valid.');
    return inv;
  }

  /** Claim a player of that name with no login yet, so earlier matches stay theirs, or make one. */
  function claimName(name: string, fields: Partial<Player>): Player {
    const problem = nameProblem(name);
    if (problem) throw new AuthError(400, problem);
    const first = !players().some(hasLogin);
    const existing = byName(name);
    if (existing && hasLogin(existing)) throw new AuthError(409, 'That name is taken.');
    const p: Player = { ...(existing ?? { id: store.newId(), name: name.trim(), createdAt: nowIso() }), ...fields, ...(first ? { admin: true } : {}) };
    return store.put('players', p);
  }

  /** Run inside the sign-up transaction, so a code revoked or expired meanwhile is refused. */
  function useInvite(inv: Admission, p: Player) {
    if (inv === 'ok') return;
    if (inv === 'open') {
      if (players().some((x) => x.id !== p.id && hasLogin(x))) throw new AuthError(400, 'Enter an invite code.');
      return;
    }
    const now = store.get<Invite>('invites', inv.id);
    if (!inviteWorks(now)) throw new AuthError(400, 'That invite code is not valid.');
    store.put<Invite>('invites', { ...now, joined: [...(now.joined ?? []), p.name] });
  }

  const view = (p: Player) => ({ id: p.id, name: p.name, admin: !!p.admin, discord: p.discordName ?? null, password: !!p.passwordHash, prefs: p.prefs ?? {} });

  app.use('/api/*', identify, sameOrigin);

  // ---------- sign in / up / out ----------
  app.get('/api/auth/me', (c) => {
    const p = c.get('player');
    // The game client reads `workspace` to send a player back here when they leave a game.
    if (p) return c.json({ ...view(p), ...(opts.publicUrl ? { workspace: opts.publicUrl.replace(/\/$/, '') } : {}) });
    if (c.get('legacy')) return c.json({ legacy: true, admin: true });
    if (c.get('service')) return c.json({ service: true, admin: false });
    return c.json({ error: 'Sign in required.' }, 401);
  });

  app.get('/api/auth/check', (c) => (c.get('player') ? c.body(null, 204) : c.body(null, 401)));

  // The game server lets only signed-in profiles watch a game: the client asks here for a ticket
  // just before it spectates. The team password alone does not get one.
  app.get('/api/auth/spectate-ticket', (c) => {
    const p = me(c);
    if (!opts.spectateKey) return c.json({ error: 'Spectating is not set up on this workspace.' }, 404);
    const game = c.req.query('game')?.trim() ?? '';
    if (!/^[A-Za-z0-9_-]{1,64}$/.test(game)) return c.json({ error: 'Name a game code.' }, 400);
    return c.json({ ticket: spectateTicket(opts.spectateKey, game, p.name, Date.now() + SPECTATE_TICKET_MS) });
  });

  app.post('/api/auth/login', async (c) => {
    sweep();
    const { name, password } = await body(c);
    // Limit by name: client-sent forwarding headers can't reset it.
    const key = typeof name === 'string' ? name.trim().toLowerCase().slice(0, 40) : '';
    const f = failures.get(key);
    if (f && f.n >= 10 && f.until > Date.now()) return c.json({ error: 'Too many tries. Wait a few minutes.' }, 429);
    const p = key ? byName(key) : undefined;
    const pw = typeof password === 'string' ? password : '';
    // Same work whether or not the name has a password, so timing doesn't tell.
    const ok = (await checkPassword(pw, p?.passwordHash ?? DUMMY_HASH)) && !!p?.passwordHash && !p.disabled;
    if (!ok) {
      if (failures.size < 10000) failures.set(key, { n: (f?.n ?? 0) + 1, until: Date.now() + 15 * 60e3 });
      return c.json({ error: 'Wrong name or password.' }, 401);
    }
    failures.delete(key);
    startSession(c, p!);
    return c.json(view(p!));
  });

  app.post('/api/auth/signup', async (c) => {
    sweep();
    const b = await body(c);
    const pt = getCookie(c, PENDING_COOKIE);
    const pd = pt ? pending.get(sha(pt)) : undefined;
    if (!pd && (typeof b.password !== 'string' || b.password.length < 8)) throw new AuthError(400, 'Passwords need at least 8 characters.');
    const inv = admission(b.invite, !!pd?.inGuild);
    const fields: Partial<Player> = {};
    if (typeof b.password === 'string' && b.password) {
      if (b.password.length < 8) throw new AuthError(400, 'Passwords need at least 8 characters.');
      fields.passwordHash = await hashPassword(b.password);
    }
    if (pd) {
      if (players().some((p) => p.discordId === pd.discordId)) throw new AuthError(409, 'That Discord account already has a profile.');
      Object.assign(fields, { discordId: pd.discordId, discordName: pd.discordName });
    }
    const p = store.transaction(() => { const p = claimName(String(b.name ?? ''), fields); useInvite(inv, p); return p; });
    if (pt) { pending.delete(sha(pt)); deleteCookie(c, PENDING_COOKIE, { path: '/' }); }
    startSession(c, p);
    return c.json(view(p), 201);
  });

  /**
   * Set a new password with a reset link. Without `password` it only says whose link it is, so the
   * page can show the name. The token is in the link's #fragment, so no server log holds it.
   */
  app.post('/api/auth/reset', async (c) => {
    const { token: t, password } = await body(c);
    const find = () => {
      const r = typeof t === 'string' && t ? store.get<PasswordReset>('passwordResets', sha(t)) : undefined;
      const p = r && r.expiresAt > nowIso() ? store.get<Player>('players', r.playerId) : undefined;
      if (!p || p.disabled || !hasLogin(p)) throw new AuthError(400, 'This link has expired or was already used. Ask an admin for a new one.');
      return p;
    };
    const name = find().name;
    if (password === undefined) return c.json({ name });
    if (typeof password !== 'string' || password.length < 8) throw new AuthError(400, 'Passwords need at least 8 characters.');
    const passwordHash = await hashPassword(password);
    // Looked up again after the wait: the link works once, and an admin may have just turned the profile off.
    const p = store.transaction(() => {
      const p = store.put<Player>('players', { ...find(), passwordHash });
      endResetsOf(p.id);
      endSessionsOf(p.id);
      return p;
    });
    failures.delete(p.name.toLowerCase());
    startSession(c, p);
    return c.json(view(p));
  });

  app.post('/api/auth/logout', (c) => {
    const t = getCookie(c, COOKIE);
    if (t) store.delete('authSessions', sha(t));
    deleteCookie(c, COOKIE, { path: '/' });
    return c.json({ ok: true });
  });

  // ---------- Discord ----------
  app.get('/api/auth/discord', (c) => {
    if (!discord) return c.json({ error: 'Discord sign-in is not set up.' }, 404);
    sweep();
    const state = token();
    const linkTo = c.req.query('link') ? c.get('player')?.id : undefined;
    oauthStates.set(state, { next: safeNext(c.req.query('next')), linkTo, exp: Date.now() + 10 * 60e3 });
    // Tie the state to this browser, so nobody can hand someone else a finished sign-in.
    setCookie(c, OAUTH_COOKIE, state, { ...cookieOpts(c), maxAge: 10 * 60 });
    const q = new URLSearchParams({
      client_id: discord.clientId, response_type: 'code', redirect_uri: `${origin(c)}/api/auth/discord/callback`,
      scope: discord.guildId ? 'identify guilds' : 'identify', state, prompt: 'none',
    });
    return c.redirect(`https://discord.com/oauth2/authorize?${q}`);
  });

  app.get('/api/auth/discord/callback', async (c) => {
    if (!discord) return c.json({ error: 'Discord sign-in is not set up.' }, 404);
    const state = c.req.query('state') ?? '';
    const st = oauthStates.get(state);
    oauthStates.delete(state);
    const bound = getCookie(c, OAUTH_COOKIE);
    deleteCookie(c, OAUTH_COOKIE, { path: '/' });
    const code = c.req.query('code');
    if (!st || st.exp < Date.now() || !code || !bound || !sameSecret(bound, state)) return c.redirect('/?error=discord');
    let user: { id: string; username: string; global_name?: string | null };
    let inGuild = false;
    try {
      const tr = await doFetch('https://discord.com/api/oauth2/token', {
        method: 'POST',
        headers: { 'content-type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ client_id: discord.clientId, client_secret: discord.clientSecret, grant_type: 'authorization_code', code, redirect_uri: `${origin(c)}/api/auth/discord/callback` }),
      });
      if (!tr.ok) throw new Error(`token ${tr.status}`);
      const { access_token } = await tr.json() as { access_token: string };
      const auth = { authorization: `Bearer ${access_token}` };
      const ur = await doFetch('https://discord.com/api/users/@me', { headers: auth });
      if (!ur.ok) throw new Error(`user ${ur.status}`);
      user = await ur.json() as typeof user;
      if (discord.guildId) {
        const gr = await doFetch('https://discord.com/api/users/@me/guilds', { headers: auth });
        if (gr.ok) inGuild = ((await gr.json()) as { id: string }[]).some((g) => g.id === discord.guildId);
      }
    } catch (e) {
      console.error('Discord sign-in failed:', e);
      return c.redirect('/?error=discord');
    }
    const discordName = user.global_name || user.username;
    const owner = players().find((p) => p.discordId === user.id);
    if (st.linkTo) {
      const p = store.get<Player>('players', st.linkTo);
      if (!p) return c.redirect('/?error=discord');
      if (owner && owner.id !== p.id) return c.redirect('/?error=discord-taken#/profile');
      store.put('players', { ...p, discordId: user.id, discordName });
      return c.redirect('/#/profile');
    }
    if (owner) {
      if (owner.disabled) return c.redirect('/?error=disabled');
      if (owner.discordName !== discordName) store.put('players', { ...owner, discordName });
      startSession(c, owner);
      return c.redirect(st.next);
    }
    const t = token();
    pending.set(sha(t), { discordId: user.id, discordName, suggested: discordName.slice(0, NAME_MAX), inGuild, next: st.next, exp: Date.now() + 15 * 60e3 });
    setCookie(c, PENDING_COOKIE, t, { ...cookieOpts(c), maxAge: 15 * 60 });
    return c.redirect(`/?signup=discord&next=${encodeURIComponent(st.next)}`);
  });

  /** A Discord sign-in waiting for a name (and an invite, outside the team's server). */
  app.get('/api/auth/pending', (c) => {
    const t = getCookie(c, PENDING_COOKIE);
    const pd = t ? pending.get(sha(t)) : undefined;
    if (!pd || pd.exp < Date.now()) return c.json({ error: 'Nothing pending.' }, 404);
    return c.json({ discordName: pd.discordName, name: pd.suggested, needsInvite: !pd.inGuild, next: pd.next });
  });

  // ---------- game client hand-off ----------
  /**
   * Game domain, from nginx when a visitor isn't signed in there. Marks this
   * browser with a nonce, so a ticket only works in the browser that asked.
   */
  app.get('/api/auth/sso/start', (c) => {
    if (!gameUrl || !opts.publicUrl) return c.text('Game sign-in needs GAME_URL and PUBLIC_URL on the workspace.', 404);
    const nonce = token();
    setCookie(c, SSO_COOKIE, nonce, { ...cookieOpts(c), maxAge: 10 * 60 });
    const next = safeNext(c.req.header('x-original-uri'));
    return c.redirect(`${opts.publicUrl.replace(/\/$/, '')}/api/auth/sso?${new URLSearchParams({ next, nonce })}`);
  });

  /** Workspace domain: sign in here if needed, then send a one-time ticket back. */
  app.get('/api/auth/sso', (c) => {
    if (!gameUrl) return c.json({ error: 'No game client is set up.' }, 404);
    sweep();
    const next = safeNext(c.req.query('next'));
    const nonce = c.req.query('nonce') ?? '';
    if (!nonce) return c.redirect(`${gameUrl.replace(/\/$/, '')}${next}`);
    const p = c.get('player');
    if (!p) return c.redirect(`/?next=${encodeURIComponent(`/api/auth/sso?${new URLSearchParams({ next, nonce })}`)}`);
    const t = token();
    tickets.set(sha(t), { playerId: p.id, nonce, exp: Date.now() + 60e3 });
    return c.redirect(`${gameUrl.replace(/\/$/, '')}/api/auth/sso/redeem?${new URLSearchParams({ ticket: t, next })}`);
  });

  /** Game domain: trade the ticket for a session there. */
  app.get('/api/auth/sso/redeem', (c) => {
    const key = sha(c.req.query('ticket') ?? '');
    const tk = tickets.get(key);
    tickets.delete(key);
    const nonce = getCookie(c, SSO_COOKIE);
    deleteCookie(c, SSO_COOKIE, { path: '/' });
    const ok = tk && tk.exp > Date.now() && !!nonce && sameSecret(nonce, tk.nonce);
    const p = ok ? store.get<Player>('players', tk.playerId) : undefined;
    if (!p || p.disabled) return c.html('<p>That sign-in link has expired. <a href="/">Try again</a>.</p>', 400);
    startSession(c, p, 'game');
    return c.redirect(safeNext(c.req.query('next')));
  });

  // ---------- own profile ----------
  app.put('/api/auth/me/prefs', async (c) => {
    const p = me(c);
    const b = await body(c);
    const prefs: PlayerPrefs = { ...(p.prefs ?? {}) };
    if ('stops' in b) {
      if (!Array.isArray(b.stops) || b.stops.length > 60 || !b.stops.every((s: any) => s && typeof s.phase === 'string' && typeof s.scope === 'string' && s.phase.length <= 40 && s.scope.length <= 40)) throw new AuthError(400, 'stops must be a list of { phase, scope }.');
      prefs.stops = b.stops.map((s: any) => ({ phase: s.phase, scope: s.scope }));
    }
    store.put('players', { ...p, prefs });
    return c.json(prefs);
  });

  app.post('/api/auth/me/password', async (c) => {
    const p = me(c);
    const { current, password } = await body(c);
    if (p.passwordHash && !(typeof current === 'string' && await checkPassword(current, p.passwordHash))) throw new AuthError(400, 'Current password is wrong.');
    if (typeof password !== 'string' || password.length < 8) throw new AuthError(400, 'Passwords need at least 8 characters.');
    const passwordHash = await hashPassword(password);
    // The profile as it is now: it may have changed while the password was checked.
    store.put('players', { ...store.get<Player>('players', p.id)!, passwordHash });
    endResetsOf(p.id);
    const t = getCookie(c, COOKIE);
    endSessionsOf(p.id, t ? sha(t) : undefined);
    return c.json({ ok: true });
  });

  app.post('/api/auth/me/discord/unlink', (c) => {
    const p = me(c);
    if (!p.passwordHash) throw new AuthError(400, 'Set a password first, or you could not sign in.');
    const { discordId: _id, discordName: _n, ...rest } = p;
    store.put('players', rest as Player);
    return c.json({ ok: true });
  });

  // ---------- admin ----------
  // Anyone signed in can make invites. Admins see and revoke all of them and pick how long they last;
  // everyone else sees their own, which last MEMBER_INVITE_DAYS.
  const isAdmin = (c: Context) => !!c.get('legacy') || !!me(c).admin;
  const mine = (c: Context, i: Invite) => isAdmin(c) || i.createdBy === me(c).name;
  app.get('/api/auth/invites', (c) => {
    const all = isAdmin(c);
    return c.json(store.all<Invite>('invites').filter((i) => inviteWorks(i) && (all || mine(c, i))));
  });
  app.post('/api/auth/invites', (c) => {
    const asked = Number(c.req.query('days'));
    const days = !isAdmin(c) ? MEMBER_INVITE_DAYS
      : Number.isFinite(asked) && asked > 0 ? Math.min(Math.round(asked), INVITE_MAX_DAYS) || 1 : INVITE_DAYS;
    const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
    const code = Array.from(randomBytes(8), (b) => alphabet[b % alphabet.length]).join('');
    return c.json(store.put<Invite>('invites', { id: code, createdBy: c.get('player')?.name ?? 'team', createdAt: nowIso(), expiresAt: inDays(days), joined: [] }), 201);
  });
  app.delete('/api/auth/invites/:code', (c) => {
    const inv = store.get<Invite>('invites', c.req.param('code'));
    if (inv && !mine(c, inv)) throw new AuthError(403, 'You can only revoke your own invites.');
    store.delete('invites', c.req.param('code'));
    return c.json({ ok: true });
  });
  app.get('/api/auth/accounts', (c) => {
    admin(c);
    return c.json(players().filter(hasLogin).map((p) => ({ id: p.id, name: p.name, admin: !!p.admin, disabled: !!p.disabled, discord: p.discordName ?? null, createdAt: p.createdAt })));
  });
  app.patch('/api/auth/accounts/:id', async (c) => {
    admin(c);
    const p = store.get<Player>('players', c.req.param('id'));
    if (!p || !hasLogin(p)) throw new AuthError(404, 'Profile not found.');
    if (p.id === c.get('player')?.id) throw new AuthError(400, 'You cannot change your own access.');
    const b = await body(c);
    const next = { ...p };
    if (typeof b.admin === 'boolean') next.admin = b.admin;
    if (typeof b.disabled === 'boolean') next.disabled = b.disabled;
    store.put('players', next);
    if (next.disabled) {
      endSessionsOf(p.id);
      endResetsOf(p.id);
      // Notes keys go too, so turning the account back on doesn't bring old copies of them back.
      for (const k of store.all<{ id: string; playerId: string }>('notesKeys')) if (k.playerId === p.id) store.delete('notesKeys', k.id);
      // So do the invites they made, or they could join again under another name.
      for (const i of store.all<Invite>('invites')) if (i.createdBy === p.name) store.delete('invites', i.id);
    }
    return c.json({ id: next.id, name: next.name, admin: !!next.admin, disabled: !!next.disabled });
  });

  /** A one-time link for someone who forgot their password. A new one replaces the last. */
  app.post('/api/auth/accounts/:id/reset', (c) => {
    admin(c);
    const p = store.get<Player>('players', c.req.param('id'));
    if (!p || !hasLogin(p)) throw new AuthError(404, 'Profile not found.');
    if (p.disabled) throw new AuthError(400, 'This profile is turned off.');
    const t = token();
    const by = c.get('player')?.name ?? 'team';
    const expiresAt = new Date(Date.now() + RESET_HOURS * 36e5).toISOString();
    store.transaction(() => {
      endResetsOf(p.id);
      store.put<PasswordReset>('passwordResets', { id: sha(t), playerId: p.id, by, createdAt: nowIso(), expiresAt });
      store.put('log', { id: store.newId(), at: nowIso(), what: `Password reset link for ${p.name}, made by ${by}` });
    });
    return c.json({ path: `/#/reset/${t}`, expiresAt }, 201);
  });

  return { guard, authRequired };
}
