// Adversarial review 2026-12-18, area "saved data": a check, not a finding. The match record, the
// players' game notes and an opening hand reach the workspace in any order (the game server's outbox
// and each table's own retries are independent); what is filed must not depend on the order.
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

type Jar = { cookie: string };
const team = { authorization: 'Bearer team-secret' };
const other = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');

async function setup() {
  const store = new Store(':memory:');
  const app = createApp({ store, cards, teamPassword: 'team-secret', decisionsDir: mkdtempSync(path.join(tmpdir(), 'sd-')), auth: { gameUrl: 'https://game.test', publicUrl: 'https://ws.test' } });
  const call = async (jar: Jar | null, method: string, p: string, body?: unknown, headers: Record<string, string> = {}) => {
    const res = await app.request(`http://ws.test${p}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(jar?.cookie ? { cookie: jar.cookie } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
    const sc = res.headers.getSetCookie()[0];
    if (sc && jar) jar.cookie = sc.split(';')[0];
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
  const dave: Jar = { cookie: '' }, sam: Jar = { cookie: '' }, ana: Jar = { cookie: '' };
  for (const [jar, name] of [[dave, 'Dave'], [sam, 'Sam'], [ana, 'Ana']] as const) {
    expect((await call(jar, 'POST', '/api/auth/signup', { name, password: 'long enough', invite: 'team-secret' })).status).toBe(201);
  }
  const ours = (await call(sam, 'POST', '/api/decks', { name: 'Izzet Prowess', format: 'standard', text: izzet, kind: 'ours' })).json;
  const gauntlet = (await call(sam, 'POST', '/api/decks', { name: 'Other', format: 'standard', text: other, kind: 'gauntlet' })).json;
  const ingest = (rec: unknown) => call(null, 'POST', '/api/ingest/match', rec, team);
  return { app, store, call, dave, sam, ana, ours, gauntlet, ingest };
}
const record = (recordId: string, over: Record<string, unknown> = {}) => ({
  engine: { name: 'phase-rs', version: '0.145.0' }, recordId, complete: true, format: 'standard',
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: other }],
  games: [{ number: 1, onPlay: 0, winner: 0 }, { number: 2, onPlay: 1, winner: 1 }, { number: 3, onPlay: 0, winner: 0 }],
  ...over,
});
/** Sam hosts a counted lobby game with `versionId`, Ana joins with the gauntlet list, the game starts. */
async function lobbyGame(t: Awaited<ReturnType<typeof setup>>, versionId: string) {
  const h = await t.call(t.sam, 'POST', '/api/play', { versionId, opponent: 'teammate', host: true, match: 'bo3', mode: 'counted' });
  expect(h.status).toBe(200);
  const code = new URL(h.json.url).searchParams.get('code')!;
  await t.call(t.sam, 'POST', '/api/auth/lobby', { id: h.json.game.id, status: 'waiting' });
  expect((await t.call(t.ana, 'POST', '/api/play', { versionId: t.gauntlet.version.id, opponent: 'teammate', join: h.json.game.id })).status).toBe(200);
  await t.call(t.sam, 'POST', '/api/auth/lobby', { id: h.json.game.id, status: 'started' });
  return code;
}

const seven = ['Island', 'Island', 'Mountain', 'Mountain', 'Opt', 'Lightning Strike', 'Monastery Swiftspear'];
function permutations<T>(xs: T[]): T[][] {
  if (xs.length <= 1) return [xs];
  return xs.flatMap((x, i) => permutations([...xs.slice(0, i), ...xs.slice(i + 1)]).map((rest) => [x, ...rest]));
}

describe('delivery order of a match and what the players wrote about it', () => {
  it('files the same match, notes, loss reasons and hand whatever arrives first', async () => {
    const ops = ['record', 'samNote2', 'anaNote1', 'samHand1', 'samHandNote1'] as const;
    const outcomes = new Map<string, string[]>();
    for (const order of permutations([...ops])) {
      // The hand's note is typed after the hand is kept.
      if (order.indexOf('samHandNote1') < order.indexOf('samHand1')) continue;
      const t = await setup();
      const code = await lobbyGame(t, t.ours.version.id);
      const key = `${code}-1`;
      const run: Record<(typeof ops)[number], () => Promise<{ status: number }>> = {
        record: () => t.ingest(record(`${code}-1-aa`)),
        // Sam lost game 2, Ana lost game 1.
        samNote2: () => t.call(t.sam, 'PUT', '/api/auth/game-notes', { key, game: 2, note: 'Kept a loose seven', lossReason: 'Mulligans and draws' }),
        anaNote1: () => t.call(t.ana, 'PUT', '/api/auth/game-notes', { key, game: 1, note: 'Flooded', lossReason: 'Matchup' }),
        samHand1: () => t.call(t.sam, 'PUT', '/api/auth/opening-hands', { key, game: 1, mulligans: 0, seen: [seven], bottom: [] }),
        samHandNote1: () => t.call(t.sam, 'PUT', '/api/auth/opening-hands', { key, game: 1, note: 'Two-lander, kept on the play' }),
      };
      for (const op of order) expect((await run[op]()).status, `${op} in ${order.join(' > ')}`).toBeLessThan(300);
      // The game server's delivery is at-least-once: the record comes a second time at the end.
      expect((await run.record()).status).toBe(200);
      const matches = t.store.all<any>('matches');
      const hands = t.store.all<any>('hands');
      const outcome = JSON.stringify({
        matches: matches.map((m) => ({ a: m.aVersionId === t.ours.version.id, b: m.bVersionId === t.gauntlet.version.id, mode: t.store.get<any>('sessions', m.sessionId).mode, tags: m.tags, games: m.games.map((g: any) => [g.number, g.winner, g.note ?? '', g.lossReason ?? '']) })),
        hands: hands.map((h) => ({ player: h.player, game: h.game, version: h.versionId === t.ours.version.id, side: h.side, won: h.won, seen: h.seen, note: h.note, opponent: h.opponent })),
      });
      outcomes.set(outcome, [...(outcomes.get(outcome) ?? []), order.join(' > ')]);
    }
    const summary = [...outcomes.entries()].map(([o, orders]) => ({ orders: orders.length, example: orders[0], outcome: JSON.parse(o) }));
    expect(summary, JSON.stringify(summary, null, 1)).toHaveLength(1);
    const only = summary[0].outcome;
    expect(only.matches).toHaveLength(1);
    expect(only.matches[0]).toMatchObject({ a: true, b: true, mode: 'counted' });
    expect(only.matches[0].games).toEqual([[1, 'a', 'Ana: Flooded', 'Matchup'], [2, 'b', 'Sam: Kept a loose seven', 'Mulligans and draws'], [3, 'a', '', '']]);
    expect(only.hands).toEqual([{ player: 'Sam', game: 1, version: true, side: 'play', won: true, seen: [seven], note: 'Two-lander, kept on the play', opponent: 'Other' }]);
  }, 120_000);
});
