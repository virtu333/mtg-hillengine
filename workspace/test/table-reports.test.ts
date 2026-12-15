import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards } from './fixtures.ts';

type App = ReturnType<typeof createApp>;

function browser(app: App) {
  const jar = new Map<string, string>();
  return async (method: string, path: string, body?: unknown) => {
    const cookie = [...jar].map(([k, v]) => `${k}=${v}`).join('; ');
    const res = await app.request(`http://ws.test${path}`, {
      method,
      headers: { host: 'ws.test', 'content-type': 'application/json', ...(cookie ? { cookie } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const sc of res.headers.getSetCookie()) {
      const [kv] = sc.split(';');
      const [k, v] = kv.split('=');
      if (v) jar.set(k, v);
    }
    const text = await res.text();
    let json: any; try { json = JSON.parse(text); } catch { json = text; }
    return { status: res.status, json };
  };
}

describe('game table hang reports', () => {
  it('takes a report from a signed-in player and shows the list to admins only', async () => {
    const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
    const dave = browser(app);
    const ana = browser(app);
    const nobody = browser(app);
    await dave('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });

    expect((await nobody('POST', '/api/auth/table-reports', { prompt: 'ChooseFromZone', waited: 30 })).status).toBe(401);
    expect((await ana('POST', '/api/auth/table-reports', { prompt: 'not a kind!', waited: 30 })).status).toBe(400);
    const sent = await ana('POST', '/api/auth/table-reports', { prompt: 'ChooseFromZone', waited: 31.6, key: 'ABCD-3', table: 'new' });
    expect(sent.status).toBe(201);
    expect(sent.json).toMatchObject({ player: 'Ana', prompt: 'ChooseFromZone', waited: 32, key: 'ABCD-3', table: 'new' });

    expect((await ana('GET', '/api/table-reports')).status).toBe(403);
    const list = await dave('GET', '/api/table-reports');
    expect(list.status).toBe(200);
    expect(list.json).toHaveLength(1);
    expect(list.json[0].prompt).toBe('ChooseFromZone');
  });

  it('takes a player report with a note and links it to the game for admins', async () => {
    const store = new Store(':memory:');
    const app = createApp({ store, cards, teamPassword: 'team-secret' });
    const dave = browser(app);
    const ana = browser(app);
    await dave('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });

    const report = { kind: 'player', note: ' Blockers never showed ', key: 'ABCD-3', turn: 5, step: 'DeclareBlockers', prompt: 'DeclareBlockers', log: ['Ana casts Duress', 'You draw a card'], table: 'new', client: '0.145.0 abc123', mode: 'online' };
    expect((await ana('POST', '/api/auth/table-reports', { ...report, note: '  ' })).status).toBe(400);
    expect((await ana('POST', '/api/auth/table-reports', { ...report, log: Array(41).fill('x') })).status).toBe(400);
    expect((await ana('POST', '/api/auth/table-reports', { ...report, step: 'not a step!' })).status).toBe(400);
    const sent = await ana('POST', '/api/auth/table-reports', report);
    expect(sent.status).toBe(201);
    expect(sent.json).toMatchObject({ kind: 'player', player: 'Ana', note: 'Blockers never showed', turn: 5, log: report.log, client: '0.145.0 abc123' });
    // A report from a game with no code (vs the AI) is fine too.
    expect((await ana('POST', '/api/auth/table-reports', { kind: 'player', note: 'Goldfish froze', table: 'new', mode: 'ai' })).status).toBe(201);
    await ana('POST', '/api/auth/table-reports', { prompt: 'ChooseFromZone', waited: 12, key: 'ABCD-3' });

    store.put('decisionLogs', { id: 'd1', recordId: 'ABCD-3-9f2c', bytes: 1, receivedAt: new Date().toISOString() });
    store.put('matches', { id: 'm1', sessionId: 's1', source: 'engine', engine: { recordId: 'ABCD-3-9f2c' }, games: [] } as any);

    const list = await dave('GET', '/api/table-reports');
    expect(list.json.map((r: any) => r.kind)).toEqual(['hang', 'player', 'player']);
    expect(list.json[2]).toMatchObject({ note: 'Blockers never showed', recordId: 'ABCD-3-9f2c', matchId: 'm1', sessionId: 's1' });
    expect(list.json[1].recordId).toBeUndefined();
  });
});

describe('workspace feedback', () => {
  it('takes a note with its page and lists it with the table reports', async () => {
    const app = createApp({ store: new Store(':memory:'), cards, teamPassword: 'team-secret' });
    const dave = browser(app);
    const ana = browser(app);
    const nobody = browser(app);
    await dave('POST', '/api/auth/signup', { name: 'Dave', password: 'long enough', invite: 'team-secret' });
    await ana('POST', '/api/auth/signup', { name: 'Ana', password: 'long enough', invite: 'team-secret' });

    const fb = { kind: 'player', table: 'workspace', note: 'Matchups grid is hard to read', page: '#/matchups' };
    expect((await nobody('POST', '/api/auth/table-reports', fb)).status).toBe(401);
    expect((await ana('POST', '/api/auth/table-reports', { ...fb, note: ' ' })).status).toBe(400);
    expect((await ana('POST', '/api/auth/table-reports', { ...fb, page: 'javascript:alert(1)' })).status).toBe(400);
    expect((await ana('POST', '/api/auth/table-reports', { table: 'workspace', prompt: 'X', waited: 3 })).status).toBe(400);
    const sent = await ana('POST', '/api/auth/table-reports', fb);
    expect(sent.status).toBe(201);
    expect(sent.json).toMatchObject({ kind: 'player', table: 'workspace', player: 'Ana', page: '#/matchups' });

    const list = await dave('GET', '/api/table-reports');
    expect(list.json).toHaveLength(1);
    expect(list.json[0]).toMatchObject({ table: 'workspace', note: 'Matchups grid is hard to read', page: '#/matchups' });
  });
});
