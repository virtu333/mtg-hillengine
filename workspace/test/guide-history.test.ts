import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';

type App = ReturnType<typeof createApp>;
function browser(app: App) {
  let cookie = '';
  return async (method: string, path: string, body?: unknown) => {
    const res = await app.request(`http://ws.test${path}`, { method, headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
    const sc = res.headers.getSetCookie()[0];
    if (sc) cookie = sc.split(';')[0];
    const text = await res.text(); let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}

async function setup() {
  const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
  const sam = browser(app);
  const ana = browser(app);
  await sam('POST', '/api/auth/signup', { name: 'Sam', password: 'long enough', invite: 'team-secret' });
  await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });
  const d = (await sam('POST', '/api/decks', { name: 'Izzet', text: izzet })).json;
  const g = (await sam('POST', '/api/guides', { deckVersionId: d.version.id })).json;
  return { sam, ana, g, unknown: g.branches[0] };
}

afterEach(() => vi.useRealTimers());

describe('sideboard guide edits', () => {
  it('saves one matchup at a time, so two people on different matchups both keep their work', async () => {
    const { sam, ana, g, unknown } = await setup();
    const ramp = { id: 'ramp', opponent: 'Ramp', side: 'either', ins: [], outs: [] };
    expect((await ana('PATCH', `/api/guides/${g.id}`, { branch: ramp, base: null })).status).toBe(200);
    const mine = { ...unknown, note: 'Keep cheap spells' };
    expect((await sam('PATCH', `/api/guides/${g.id}`, { branch: mine, base: unknown })).status).toBe(200);
    const now = (await sam('GET', `/api/guides/${g.id}`)).json;
    expect(now.branches.map((b: any) => [b.opponent, b.note])).toEqual([['unknown', 'Keep cheap spells'], ['Ramp', undefined]]);
  });

  it('refuses a change to a matchup someone else changed since, and says who', async () => {
    const { sam, ana, g, unknown } = await setup();
    await ana('PATCH', `/api/guides/${g.id}`, { branch: { ...unknown, note: 'Ana was here' }, base: unknown });
    const r = await sam('PATCH', `/api/guides/${g.id}`, { branch: { ...unknown, note: 'Sam was here' }, base: unknown });
    expect(r.status).toBe(409);
    expect(r.json).toMatchObject({ conflict: true, error: 'Ana changed this matchup since you opened it.', branch: { note: 'Ana was here' } });
    // Removing it is refused the same way.
    expect((await sam('PATCH', `/api/guides/${g.id}`, { removeBranch: unknown.id, base: unknown })).status).toBe(409);
  });

  it('keeps one earlier state per spell of edits, and restores it', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-15T10:00:00Z'));
    const { sam, ana, g, unknown } = await setup();
    let base = unknown;
    for (const note of ['a', 'ab', 'abc']) {
      const next = { ...unknown, note };
      await sam('PATCH', `/api/guides/${g.id}`, { branch: next, base });
      base = next;
    }
    // Three quick saves by Sam: only the state before them is kept.
    let history = (await sam('GET', `/api/guides/${g.id}/history`)).json;
    expect(history.map((s: any) => s.branches[0].note)).toEqual([undefined]);
    // Ana edits later: Sam's state is kept, with his name.
    vi.setSystemTime(new Date('2026-12-15T10:20:00Z'));
    await ana('PATCH', `/api/guides/${g.id}`, { branch: { ...unknown, note: 'Ana' }, base });
    history = (await sam('GET', `/api/guides/${g.id}/history`)).json;
    expect(history.map((s: any) => [s.by, s.branches[0].note])).toEqual([['Sam', 'abc'], [undefined, undefined]]);
    // Sam puts his version back; Ana's is kept, so the restore can be undone.
    const restored = (await sam('POST', `/api/guides/${g.id}/restore`, { saveId: history[0].id })).json;
    expect(restored.branches[0].note).toBe('abc');
    history = (await sam('GET', `/api/guides/${g.id}/history`)).json;
    expect(history[0]).toMatchObject({ by: 'Ana', branches: [{ note: 'Ana' }] });
  });

  it('still takes a whole guide, and keeps the state it replaced', async () => {
    const { sam, g } = await setup();
    const r = await sam('PATCH', `/api/guides/${g.id}`, { branches: [{ id: 'x', opponent: 'Ramp', side: 'play', ins: [], outs: [] }] });
    expect(r.json.branches.map((b: any) => b.opponent)).toEqual(['Ramp']);
    expect((await sam('GET', `/api/guides/${g.id}/history`)).json[0].branches[0].opponent).toBe('unknown');
  });
});
