import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { validateGameRecord } from '../shared/engine.ts';
import { phaseStartUrl } from '../shared/phase.ts';
import { cards, izzet } from './fixtures.ts';

// Table help (rehearsal / practice / review): picked in the Play sheet, carried to the game
// client, reported back with the match and usable as a matchup filter.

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
const other = izzet.replace('4 Play with Fire', '4 Negate').replace('4 Negate\n4 Abrade', '4 Abrade');
const record = (over: Record<string, unknown> = {}) => ({
  engine: { name: 'phase-rs', version: '0.145.0' }, recordId: `r-${Math.random().toString(36).slice(2)}`, complete: true, format: 'standard',
  seats: [{ player: 'Sam', deck: izzet }, { player: 'Ana', deck: other }],
  games: [{ number: 1, onPlay: 0, winner: 0 }, { number: 2, onPlay: 1, winner: 0 }],
  ...over,
});

beforeEach(async () => {
  cookie = '';
  store = new Store(':memory:');
  app = createApp({ store, cards, teamPassword: 'team-secret', auth: { gameUrl: 'https://game.test' } });
  expect((await call('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' })).status).toBe(201);
});

describe('table help modes', () => {
  it('spells out rehearsal and review in the start link, not practice', () => {
    const url = (assist?: 'rehearsal' | 'practice' | 'review') =>
      new URL(phaseStartUrl('https://game.test/', 'Izzet (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', assist })).searchParams.get('assist');
    expect(url('rehearsal')).toBe('rehearsal');
    expect(url('review')).toBe('review');
    expect(url('practice')).toBeNull();
    expect(url()).toBeNull();
  });

  it('accepts only known modes in a match record', () => {
    expect(validateGameRecord(record({ assist: 'rehearsal' }))).toEqual([]);
    expect(validateGameRecord(record({ assist: 'open-hands' }))[0]).toMatch(/assist must be one of/);
  });

  it('keeps the pick with the play intent; a review pick is never counted', async () => {
    const d = (await call('POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet, kind: 'ours' })).json;
    const r = await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted', assist: 'rehearsal' });
    expect(new URL(r.json.url).searchParams.get('assist')).toBe('rehearsal');
    await call('POST', '/api/play', { versionId: d.version.id, mode: 'counted', assist: 'review' });
    await call('POST', '/api/play', { versionId: d.version.id, assist: 'bogus' });
    expect(store.all<any>('playIntents').map((i) => [i.mode, i.assist])).toEqual([['counted', 'rehearsal'], ['practice', 'review'], ['counted', 'practice']]);
  });

  it('files the mode with the match and filters the grid by it', async () => {
    await call('POST', '/api/decks', { name: 'Izzet', format: 'standard', text: izzet, kind: 'ours' });
    await call('POST', '/api/decks', { name: 'Other', format: 'standard', text: other, kind: 'gauntlet' });
    const s = (await call('POST', '/api/sessions', { title: 'Test night', mode: 'counted' })).json;
    for (const assist of ['rehearsal', 'practice', undefined]) {
      expect((await call('POST', '/api/ingest/match', record({ sessionId: s.id, ...(assist ? { assist } : {}) }), team)).status).toBe(201);
    }
    expect(store.all<any>('matches').map((m) => m.assist ?? null).sort()).toEqual([null, 'practice', 'rehearsal'].sort());
    const games = async (q: string) => {
      const m = (await call('GET', `/api/analytics/matrix?modes=counted&format=standard${q}`)).json;
      const row = m.rows.find((x: any) => x.deck.name === 'Izzet');
      const cell: any = Object.values(row?.cells ?? {})[0];
      return cell ? cell.matches.w + cell.matches.l + (cell.matches.d ?? 0) : 0;
    };
    expect(await games('')).toBe(3);
    expect(await games('&assist=rehearsal')).toBe(1);
    expect(await games('&assist=rehearsal,practice')).toBe(2);
  });
});
