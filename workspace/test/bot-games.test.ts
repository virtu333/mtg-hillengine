import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync, gzipSync } from 'node:zlib';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards } from './fixtures.ts';

type App = ReturnType<typeof createApp>;

/** A browser on one host that keeps its cookies and can send bytes. */
function browser(app: App, host: string) {
  const jar = new Map<string, string>();
  const req = async (method: string, url: string, body?: unknown, headers: Record<string, string> = {}) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const bytes = body instanceof Uint8Array;
    const res = await app.request(`http://${host}${url}`, {
      method,
      headers: { host, 'content-type': bytes ? 'application/gzip' : 'application/json', ...(cookie ? { cookie } : {}), ...headers },
      body: body === undefined ? undefined : bytes ? new Uint8Array(body) : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (/max-age=0/i.test(sc) || v === '') jar.delete(k); else jar.set(k, v);
    }
    return res;
  };
  return { req };
}

/** A workspace with a signed-in player on the workspace and on the game site. */
async function setup(names = ['Dave']) {
  const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret', decisionsDir: mkdtempSync(path.join(tmpdir(), 'bot-games-')), auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test' } });
  const players = [];
  for (const name of names) {
    const ws = browser(app, 'ws.test');
    const game = browser(app, 'game.test');
    await ws.req('POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' });
    const start = await game.req('GET', '/api/auth/sso/start', undefined, { 'x-original-uri': '/game/42' });
    const toWs = new URL(start.headers.get('location')!);
    const hop = new URL((await ws.req('GET', toWs.pathname + toWs.search)).headers.get('location')!);
    await game.req('GET', hop.pathname + hop.search);
    players.push({ ws, game });
  }
  return { app, players };
}

const header = (over: Record<string, unknown> = {}) => ({
  t: 'start', v: 2, host: 'browser', game: 'g-1',
  seats: [{ seat: 0, decider: 'human' }, { seat: 1, decider: 'bot', settings: 'VeryHard+read=standard' }],
  ...over,
});
const END = { t: 'end', recordId: 'g-1-7f', games: [{ number: 1, winner: 0 }], seats: [{ player: 'Dave' }, { player: 'Bot' }] };
const logText = (start: object, end: object | null = END) =>
  [start, { t: 'snap' }, { t: 'act', actor: 0 }, { t: 'act', actor: 1 }, ...(end ? [end] : [])].map((l) => JSON.stringify(l)).join('\n') + '\n';
const post = (b: ReturnType<typeof browser>, body: Uint8Array | Buffer, type = 'application/gzip') =>
  b.req('POST', '/api/auth/bot-games?game=g-1', new Uint8Array(body), { 'content-type': type });

describe('bot game decision logs', () => {
  it('takes a finished bot game from the game site and exports it with who played it', async () => {
    const { players: [dave] } = await setup();
    const text = logText(header());
    const res = await post(dave.game, gzipSync(text));
    expect(res.status).toBe(201);
    expect(await res.json()).toMatchObject({ recordId: 'bot-g-1-7f' });
    // Sent again (a retry after a lost answer): the same log, no second copy.
    expect((await post(dave.game, gzipSync(text))).status).toBe(200);

    const rows = (await (await dave.ws.req('GET', '/api/export/decisions.jsonl')).text()).trim().split('\n').map((l) => JSON.parse(l));
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ recordId: 'bot-g-1-7f', bot: { player: 'Dave', settings: 'VeryHard+read=standard' }, match: null });
    const file = await dave.ws.req('GET', rows[0].log);
    expect(gunzipSync(Buffer.from(await file.arrayBuffer())).toString()).toBe(text);

    // The review curator can pick decisions from it, and sees who played.
    const logs = await (await dave.ws.req('GET', '/api/review/logs')).json();
    expect(logs[0]).toMatchObject({ recordId: 'bot-g-1-7f', players: ['Dave', 'Bot'] });
  });

  it('keeps an uncompressed log gzipped like the rest', async () => {
    const { players: [dave] } = await setup();
    const text = logText(header());
    expect((await post(dave.game, Buffer.from(text), 'application/x-ndjson')).status).toBe(201);
    const rows = (await (await dave.ws.req('GET', '/api/export/decisions.jsonl')).text()).trim().split('\n').map((l) => JSON.parse(l));
    const file = await dave.ws.req('GET', rows[0].log);
    expect(gunzipSync(Buffer.from(await file.arrayBuffer())).toString()).toBe(text);
  });

  it('reads a long log\'s header and end line', async () => {
    const { players: [dave] } = await setup();
    const act = JSON.stringify({ t: 'act', actor: 0, action: { type: 'PassPriority' }, pad: 'x'.repeat(200) });
    const long = logText(header()).replace('\n', `\n${`${act}\n`.repeat(60_000)}`);
    expect(long.length).toBeGreaterThan(12 * 1024 * 1024);
    const res = await post(dave.game, gzipSync(long));
    expect(res.status).toBe(201);
    expect(await res.json()).toMatchObject({ recordId: 'bot-g-1-7f' });
  });

  it('refuses what is not a finished game against the bot, and another player\'s log id', async () => {
    const { app, players: [dave, ana] } = await setup(['Dave', 'Ana']);
    const signedOut = browser(app, 'game.test');
    expect((await post(signedOut, gzipSync(logText(header())))).status).toBe(401);
    // Unfinished, from the game server, between two people, garbage.
    expect((await post(dave.game, gzipSync(logText(header(), null)))).status).toBe(400);
    expect((await post(dave.game, gzipSync(logText(header({ host: 'server' }))))).status).toBe(400);
    expect((await post(dave.game, gzipSync(logText(header({ seats: [{ decider: 'human' }, { decider: 'human' }] }))))).status).toBe(400);
    expect((await post(dave.game, Buffer.from([0x1f, 0x8b, 1, 2, 3]))).status).toBe(400);
    expect((await post(dave.game, gzipSync(logText(header(), { ...END, recordId: '../x' })))).status).toBe(400);

    expect((await post(dave.game, gzipSync(logText(header())))).status).toBe(201);
    // Dave's log sent from Ana's session (Dave finished offline, Ana used the browser next).
    expect((await post(ana.game, gzipSync(logText(header())))).status).toBe(403);
    expect((await post(ana.game, gzipSync(logText(header(), { ...END, recordId: 'g-2-1' })))).status).toBe(403);
    const rows = (await (await dave.ws.req('GET', '/api/export/decisions.jsonl')).text()).trim().split('\n').map((l) => JSON.parse(l));
    expect(rows.map((r) => r.bot.player)).toEqual(['Dave']);
  });
});
