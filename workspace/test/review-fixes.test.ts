import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { exportArena, parseDecklist, resolveNames } from '../shared/decklist.ts';
import { compileGuide } from '../shared/guide.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
const call = async (method: string, path: string, body?: unknown) => {
  const res = await app.request(path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
beforeEach(() => { app = createApp({ store: new Store(':memory:'), cards }); });

const seats = (v: string) => [{ player: 'A', deckVersionId: v }, { player: 'B', deckVersionId: v }];

describe('fixes from review', () => {
  it('ingest only allows downgrading to exploration', async () => {
    const v = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.version.id;
    const base = { engine: { name: 'e', version: '1' }, complete: true, seats: seats(v), games: [{ onPlay: 0, winner: 0 }] };
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: '1', downgradeTo: 'controlled' })).status).toBe(400);
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: '2', downgradeTo: 'bogus' })).status).toBe(400);
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: '3', games: [] })).status).toBe(400);
    const s = (await call('POST', '/api/sessions', { mode: 'controlled' })).json;
    expect((await call('POST', '/api/ingest/match', { ...base, recordId: '4', sessionId: s.id, complete: false })).json.counts).toBe(false);
  });

  it('rejects malformed guide branches instead of storing them', async () => {
    const v = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.version.id;
    expect((await call('POST', '/api/guides', { deckVersionId: v, branches: [{ id: 'x', ins: [{ name: 'Negate' }] }] })).status).toBe(400);
    const ok = await call('POST', '/api/guides', { deckVersionId: v, branches: [{ id: 'x' }] });
    expect(ok.status).toBe(201);
    expect((await call('GET', '/api/guides')).status).toBe(200);
  });

  it('validates quantities in JSON lists and ingest seats', async () => {
    expect((await call('POST', '/api/decks', { name: 'X', main: [{ name: 'Opt', qty: '4' }] })).status).toBe(400);
    expect((await call('POST', '/api/decks', { name: 'X', main: [{ name: 'Opt', qty: -4 }] })).status).toBe(400);
    const r = await call('POST', '/api/ingest/match', { engine: { name: 'e', version: '1' }, recordId: 'r', complete: true, seats: [{ player: 'A', deck: { main: [{ name: 'Island', qty: 60 }] } }, { player: 'B', deck: { main: [{ name: 'Opt', qty: 'x' }] } }], games: [{ onPlay: 0, winner: 0 }] });
    expect(r.status).toBe(400);
    expect(r.json.problems.join(' ')).toMatch(/qty/);
  });

  it('keeps the companion through the edit text', () => {
    const lists = { main: [{ name: 'Opt', qty: 4 }], side: [{ name: 'Lurrus of the Dream-Den', qty: 1 }], companion: 'Lurrus of the Dream-Den' };
    const back = resolveNames(parseDecklist(exportArena(lists)), cards);
    expect(back.companion).toBe('Lurrus of the Dream-Den');
    expect(back.side).toEqual([{ name: 'Lurrus of the Dream-Den', qty: 1 }]);
  });

  it('reads a foil marker after the collector number', () => {
    expect(parseDecklist('1 Lightning Strike (M19) 152 *F*').main).toEqual([{ name: 'Lightning Strike', qty: 1 }]);
  });

  it('needs a fallback for every side a conditional branch covers', () => {
    const lists = parseDecklist(izzet);
    const b = (p: any) => ({ id: Math.random().toString(), opponent: 'X', side: 'either', ins: [], outs: [], ...p });
    const r = compileGuide(lists, [b({ condition: 'saw Y' }), b({ side: 'play' }), b({ opponent: 'unknown' })]);
    expect(r.issues.map((i) => i.message).join()).toMatch(/no fallback/);
    const ok = compileGuide(lists, [b({ condition: 'saw Y' }), b({ side: 'play' }), b({ side: 'draw' }), b({ opponent: 'unknown' })]);
    expect(ok.ok).toBe(true);
  });

  it('uses the format minimum for packets', async () => {
    const forty = (await call('POST', '/api/decks', { name: 'Sealed', format: 'limited', text: '20 Island\n20 Mountain\n\n5 Opt' })).json;
    const g = (await call('POST', '/api/guides', { deckVersionId: forty.version.id })).json;
    expect((await call('PATCH', `/api/guides/${g.id}`, { frozen: true })).status).toBe(200);
    expect((await call('POST', '/api/packets', { event: 'PTQ', pilot: 'Sam', deckVersionId: forty.version.id, guideId: g.id })).status).toBe(201);
  });

  it('rejects a finished match with no games', async () => {
    const v = (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json.version.id;
    const s = (await call('POST', '/api/sessions', { mode: 'controlled' })).json;
    expect((await call('POST', '/api/matches', { sessionId: s.id, aVersionId: v, bVersionId: v, games: [] })).status).toBe(400);
  });
});
