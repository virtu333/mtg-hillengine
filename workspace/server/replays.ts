/**
 * Replays of recorded team games.
 *
 * The Phase server replays a finished match's decision log and returns every step as one viewer
 * saw it: a seat's own view, or seat A's view with both hands face up. That is computed once per
 * view and kept next to the logs. The game site's replay page asks for it through
 * `/api/auth/replay`, which game-domain sessions may call.
 *
 * Who may watch: the whole team (the default), or, when a player in the match set it to
 * "players", only the two players and admins. Whoever may watch picks the view: both hands
 * face up, or one player's own view.
 * Only finished matches have logs, so nothing here shows a game in progress.
 */
import type { Context, Hono } from 'hono';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import path from 'node:path';
import { gzipSync, gunzipSync } from 'node:zlib';
import type { Match, Player, ReplayAccess } from '../shared/model.ts';
import { AuthError } from './auth.ts';
import { writeFileAtomic } from './files.ts';
import type { Store } from './store.ts';

/** The three views the viewer offers. `both` is seat 0 at the bottom with both hands face up. */
export const REPLAY_VIEWS = ['both', '0', '1'] as const;
export type ReplayView = (typeof REPLAY_VIEWS)[number];
/** Bumped when the Phase server's replay payload changes shape, so old cached replays are not served. */
const CACHE_VERSION = 'v4';
/**
 * A computed replay is kept this long. The Phase server's output can change
 * (a new build, a hidden-card fix) while the log stays the same, and nothing
 * else here would notice; the cache is also cleared when the workspace starts.
 */
const CACHE_MAX_AGE_MS = 24 * 60 * 60 * 1000;
/** The longest a replay may take on the Phase server. */
const PHASE_TIMEOUT_MS = 120_000;
const RECORD_ID = /^[A-Za-z0-9_-]{1,200}$/;

interface Ctx {
  store: Store;
  phase?: { url?: string; token?: string; fetch?: typeof fetch };
  /** Path of a stored gzipped Phase decision log, if there is one. */
  logPath: (recordId: string) => string | undefined;
  /** Where computed replays are kept. Off (computed every time) without one. */
  cacheDir?: string;
  authRequired: () => boolean;
}

const fail = (status: number, msg: string) => new AuthError(status, msg);
const sameName = (a?: string, b?: string) => !!a && !!b && a.toLowerCase() === b.toLowerCase();

/** The Phase match with this record id. */
export const phaseMatchOf = (store: Store, recordId: string) =>
  store.all<Match>('matches').find((m) => m.engine?.name === 'phase-rs' && m.engine.recordId === recordId);

/**
 * The Phase match this record was filed as before it was deleted (the deletion's log entry keeps
 * it), for who may see what is left of it: deleting a match does not open it to the team.
 */
export const deletedPhaseMatchOf = (store: Store, recordId: string): Match | undefined =>
  store.all<{ at: string; match?: Match }>('log')
    .filter((l) => l.match?.engine?.name === 'phase-rs' && l.match.engine.recordId === recordId)
    .sort((a, b) => a.at.localeCompare(b.at))
    .at(-1)?.match;

/** Whether this viewer may watch the match's replay. */
export function canWatchReplay(m: Match, viewer: { name?: string; admin?: boolean } | undefined, open: boolean): boolean {
  if (open) return true;
  if (!viewer) return false;
  if (viewer.admin) return true;
  if ([m.aPlayer, m.bPlayer].some((n) => sameName(n, viewer.name))) return true;
  return (m.replayAccess ?? 'team') === 'team';
}

export function mountReplays(app: Hono, ctx: Ctx) {
  const { store, phase } = ctx;
  const doFetch = phase?.fetch ?? fetch;
  const inFlight = new Map<string, Promise<Buffer>>();
  if (ctx.cacheDir) rmSync(ctx.cacheDir, { recursive: true, force: true });
  const fresh = (file: string) => {
    try { return Date.now() - statSync(file).mtimeMs < CACHE_MAX_AGE_MS; } catch { return false; }
  };

  /**
   * The replay for one view, gzipped JSON from the Phase server. Cached per log content, so a log
   * sent again with more in it is replayed again.
   */
  const replayFor = (recordId: string, view: ReplayView): Promise<Buffer> => {
    const log = ctx.logPath(recordId);
    if (!log || !existsSync(log)) return Promise.reject(fail(404, 'This match has no recording.'));
    const bytes = readFileSync(log);
    const digest = createHash('sha256').update(bytes).digest('hex').slice(0, 16);
    const key = `${recordId}.${CACHE_VERSION}.${view}.${digest}`;
    const file = ctx.cacheDir && path.join(ctx.cacheDir, `${key}.json.gz`);
    if (file && fresh(file)) return Promise.resolve(readFileSync(file));
    const running = inFlight.get(key);
    if (running) return running;
    const job = (async () => {
      if (!phase?.url) throw fail(503, 'Replays need the game server: set PHASE_SERVER_URL.');
      const seat = view === '1' ? 1 : 0;
      const hands = view === 'both' ? 'both' : 'seat';
      let res: Response;
      try {
        res = await doFetch(`${phase.url.replace(/\/$/, '')}/review/replay?seat=${seat}&hands=${hands}`, {
          method: 'POST',
          headers: { 'content-type': 'application/gzip', ...(phase.token ? { authorization: `Bearer ${phase.token}` } : {}) },
          body: new Uint8Array(bytes),
          signal: AbortSignal.timeout(PHASE_TIMEOUT_MS),
        });
      } catch {
        throw fail(502, 'The game server did not answer.');
      }
      let text: string;
      try { text = await res.text(); } catch { throw fail(502, 'The game server did not answer.'); }
      if (!res.ok) {
        let reason = String(res.status);
        try { reason = JSON.parse(text).error ?? reason; } catch { /* not JSON */ }
        throw fail(502, `The game server could not replay this match: ${reason}`);
      }
      const gz = gzipSync(text);
      if (file && ctx.cacheDir) {
        mkdirSync(ctx.cacheDir, { recursive: true });
        writeFileAtomic(file, gz);
      }
      return gz;
    })();
    inFlight.set(key, job);
    job.then(() => inFlight.delete(key), () => inFlight.delete(key));
    return job;
  };

  /** Drops every cached view of a recording, for when its log is deleted. */
  const forget = (recordId: string) => {
    if (!ctx.cacheDir || !existsSync(ctx.cacheDir)) return;
    for (const f of readdirSync(ctx.cacheDir)) if (f.startsWith(`${recordId}.`)) rmSync(path.join(ctx.cacheDir, f), { force: true });
  };

  const viewer = (c: Context): Player | undefined => c.get('player');
  const isOpen = (c: Context) => !!c.get('legacy') || !ctx.authRequired();

  /**
   * One view of a recorded match: `{"meta": {...}, "replay": <the Phase server's payload>}`.
   * Gzipped on the wire when the browser accepts it.
   */
  app.get('/api/auth/replay', async (c) => {
    const recordId = c.req.query('record') ?? '';
    const view = (c.req.query('view') ?? 'both') as ReplayView;
    if (!RECORD_ID.test(recordId)) throw fail(400, 'record is required.');
    if (!REPLAY_VIEWS.includes(view)) throw fail(400, 'view is both, 0 or 1.');
    const me = viewer(c);
    if (!me && !isOpen(c)) throw fail(401, 'Sign in to watch replays.');
    const m = phaseMatchOf(store, recordId);
    // Unfinished matches are never shown, even if a log reached us early.
    if (!m || !m.complete) throw fail(404, 'No finished match has this recording.');
    if (!canWatchReplay(m, me, isOpen(c))) throw fail(403, 'The players kept this replay to themselves.');
    const gz = await replayFor(recordId, view);
    const meta = {
      recordId,
      matchId: m.id,
      sessionId: m.sessionId,
      players: [m.aPlayer ?? 'Player 1', m.bPlayer ?? 'Player 2'],
      games: m.games.map((g) => ({ number: g.number, winner: g.winner ?? null })),
      view,
      access: m.replayAccess ?? 'team',
    };
    const body = Buffer.concat([Buffer.from(`{"meta":${JSON.stringify(meta)},"replay":`), gunzipSync(gz), Buffer.from('}')]);
    const headers: Record<string, string> = { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'private, no-store' };
    if (/\bgzip\b/.test(c.req.header('accept-encoding') ?? '')) {
      headers['content-encoding'] = 'gzip';
      return c.body(new Uint8Array(gzipSync(body)), 200, headers);
    }
    return c.body(new Uint8Array(body), 200, headers);
  });

  return { replayFor, forget };
}

/** Values a player in the match may set: who may watch its replay. */
export const REPLAY_ACCESS: ReplayAccess[] = ['team', 'players'];
