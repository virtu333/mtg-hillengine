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
});
