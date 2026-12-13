import { mkdtempSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cardMatchers, findMentions } from '../shared/mentions.ts';
import { cards, izzet } from './fixtures.ts';

let app: ReturnType<typeof createApp>;
let voiceDir: string;
const call = async (method: string, p: string, body?: unknown) => {
  const res = await app.request(p, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json: any; try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
};
const game = (w: 'a' | 'b', aOnPlay: boolean, note?: string) => ({ winner: w, aOnPlay, note });

beforeEach(() => {
  voiceDir = path.join(mkdtempSync(path.join(tmpdir(), 'voice-')), 'voice');
  app = createApp({ store: new Store(':memory:'), cards, voiceDir });
});

async function ours() { return (await call('POST', '/api/decks', { name: 'Izzet', text: izzet })).json; }

describe('ladder logging', () => {
  it('logs a match against a deck named on the spot', async () => {
    const o = await ours();
    const r = await call('POST', '/api/matches', {
      ladder: true, date: '2026-12-13', aVersionId: o.version.id, bDeck: 'Golgari Midrange', bPlayer: 'skeptic2304',
      games: [game('b', true, 'flooded'), game('a', false), game('b', true, 'kept a bad hand')], lossReasons: ['Sideboarding', 'Sideboarding', ' '], notes: 'Need more removal postboard',
    });
    expect(r.status).toBe(201);
    expect(r.json.bVersionId).toBeUndefined();
    expect(r.json.lossReasons).toEqual(['Sideboarding']);
    expect(r.json.games[0].note).toBe('flooded');
    const decks = (await call('GET', '/api/decks')).json;
    const golgari = decks.find((d: any) => d.name === 'Golgari Midrange');
    expect(golgari).toMatchObject({ kind: 'gauntlet', id: r.json.bDeckId });
    expect(golgari.latest).toBeUndefined();

    // Same day, same session; the name matches the existing deck regardless of case.
    const r2 = await call('POST', '/api/matches', { ladder: true, date: '2026-12-13', aVersionId: o.version.id, bDeck: 'golgari midrange', games: [game('a', true), game('a', false)] });
    expect(r2.json.sessionId).toBe(r.json.sessionId);
    expect(r2.json.bDeckId).toBe(golgari.id);
    const sessions = (await call('GET', '/api/sessions')).json;
    expect(sessions).toHaveLength(1);
    expect(sessions[0].mode).toBe('ladder');

    const m = (await call('GET', '/api/analytics/matrix?modes=ladder')).json;
    const cell = m.rows[0].cells[golgari.id];
    expect(cell.matches).toEqual({ w: 1, l: 1, d: 0 });
    // Match-level reasons replace "Untagged" for that match's lost games.
    expect(cell.lossReasons).toEqual({ Sideboarding: 1 });
    expect((await call('GET', '/api/analytics/matrix?modes=controlled')).json.columns).toHaveLength(0);
  });

  it('needs an opponent deck', async () => {
    const o = await ours();
    const r = await call('POST', '/api/matches', { ladder: true, aVersionId: o.version.id, games: [game('a', true)] });
    expect(r.status).toBe(400);
    expect(r.json.error).toMatch(/opponent's deck/);
  });

  it('keeps the list unknown unless one is picked, and keeps a picked list on edit', async () => {
    const o = await ours();
    const g = (await call('POST', '/api/decks', { name: 'Golgari', kind: 'gauntlet', text: izzet.replace('4 Play with Fire', '4 Negate') })).json;
    const s = (await call('POST', '/api/sessions', { title: 'T', mode: 'controlled' })).json;
    const byName = await call('POST', '/api/matches', { sessionId: s.id, aVersionId: o.version.id, bDeck: 'Golgari', games: [game('a', true)] });
    expect(byName.json).toMatchObject({ bDeckId: g.deck.id });
    expect(byName.json.bVersionId).toBeUndefined();
    const r = await call('POST', '/api/matches', { sessionId: s.id, aVersionId: o.version.id, bVersionId: g.version.id, games: [game('a', true)] });
    await call('POST', `/api/decks/${g.deck.id}/versions`, { text: izzet.replace('4 Play with Fire', '4 Abrade') });
    const e = await call('PATCH', `/api/matches/${r.json.id}`, { bDeck: 'Golgari', notes: 'edited' });
    expect(e.json.bVersionId).toBe(g.version.id);
    const sv = (await call('GET', `/api/sessions/${s.id}`)).json;
    expect(sv.matches.map((m: any) => m.bDeckName)).toEqual(['Golgari', 'Golgari v1']);
    const moved = await call('PATCH', `/api/matches/${r.json.id}`, { bDeck: 'Mono Red' });
    expect(moved.json.bVersionId).toBeUndefined();
    expect(moved.json.bDeckId).not.toBe(g.deck.id);
  });

  it('does not count a ladder mirror against our own list', async () => {
    const o = await ours();
    await call('POST', '/api/matches', { ladder: true, aVersionId: o.version.id, bDeck: 'Izzet', games: [game('a', true)] });
    const m = (await call('GET', '/api/analytics/matrix?modes=ladder')).json;
    expect(m.columns).toHaveLength(0);
  });

  it('keeps notes when the engine sends a game again', async () => {
    const o = await ours();
    const rec = { recordId: 'r1', engine: { name: 'phase', version: '1' }, complete: true, seats: [{ player: 'A', deckVersionId: o.version.id }, { player: 'B', deck: izzet.replace('4 Opt', '4 Negate') }], games: [{ number: 1, onPlay: 0, winner: 1 }] };
    const first = await call('POST', '/api/ingest/match', rec);
    expect(first.status).toBe(201);
    await call('PATCH', `/api/matches/${first.json.matchId}`, { games: [{ aOnPlay: true, winner: 'b', note: 'misplayed' }], lossReasons: ['Correct lines'] });
    await call('POST', '/api/ingest/match', rec);
    const m = (await call('GET', '/api/matches')).json[0];
    expect(m.games[0].note).toBe('misplayed');
    expect(m.lossReasons).toEqual(['Correct lines']);
    expect(m.bDeckId).toBeTruthy();
  });
});

describe('notes', () => {
  it('collects notes by matchup and by card', async () => {
    const o = await ours();
    const r = (await call('POST', '/api/matches', {
      ladder: true, aVersionId: o.version.id, bDeck: 'Azorius',
      games: [game('b', true, 'Swiftspear died to everything. Opt was fine'), game('a', false)], notes: 'Want a 4th Negate? Lightning Strike was bad.',
    })).json;
    await call('POST', '/api/matches', { ladder: true, aVersionId: o.version.id, bDeck: 'Azorius', games: [game('a', true)] });
    const notes = (await call('GET', `/api/notes/matchup?deck=${o.deck.id}&opp=${r.bDeckId}`)).json;
    expect(notes).toHaveLength(1);
    expect(notes[0]).toMatchObject({ score: '1-1', result: 'D', notes: 'Want a 4th Negate? Lightning Strike was bad.' });

    const cn = (await call('GET', `/api/decks/${o.deck.id}/card-notes`)).json;
    const by = Object.fromEntries(cn.map((c: any) => [c.name, c]));
    expect(by['Monastery Swiftspear'].notes[0]).toMatchObject({ game: 1, text: 'Swiftspear died to everything.', opponent: 'Azorius' });
    expect(by['Opt'].notes[0].text).toBe('Opt was fine');
    expect(by['Negate']).toMatchObject({ main: 0, side: 4 });
    expect(by['Lightning Strike'].notes).toHaveLength(1);
    expect(by['Island']).toBeUndefined();
  });

  it('exports the log as CSV', async () => {
    const o = await ours();
    await call('POST', '/api/matches', { ladder: true, date: '2026-12-01', aVersionId: o.version.id, bDeck: 'Azorius', bPlayer: 'Terp', games: [game('a', true, 'easy, "fast"'), game('a', false)], notes: 'line one\nline two' });
    const res = await app.request('/api/export/matches.csv');
    expect(res.headers.get('content-type')).toContain('text/csv');
    const text = await res.text();
    const [header, row] = text.split('\r\n');
    expect(header).toBe('Date,Format,Deck,Version,Pilot,Opponent,Matchup,Play/Draw,Result,Result detail,Loss reasons,Takeaways,Game notes,Session,Venue');
    expect(row).toContain('2026-12-01,standard,Izzet,v1,,Terp,Azorius,P,W,2-0,,"line one\nline two","G1: easy, ""fast""",Leagues and ladder,');
    await call('POST', '/api/matches', { ladder: true, aVersionId: o.version.id, bDeck: 'Azorius', games: [game('a', true)], notes: '=HYPERLINK("x")' });
    expect(await (await app.request('/api/export/matches.csv')).text()).toContain(`"'=HYPERLINK(""x"")"`);
  });
});

describe('voice notes', () => {
  it('stores a recording, attaches it to the match, plays it back and deletes it', async () => {
    const o = await ours();
    const up = await app.request('/api/voice?game=2', { method: 'POST', headers: { 'content-type': 'audio/webm;codecs=opus' }, body: new Uint8Array([1, 2, 3, 4]) });
    expect(up.status).toBe(201);
    const note = await up.json();
    expect(note).toMatchObject({ game: 2, mime: 'audio/webm', bytes: 4 });
    expect(note.matchId).toBeUndefined();
    const m = (await call('POST', '/api/matches', { ladder: true, aVersionId: o.version.id, bDeck: 'Azorius', games: [game('a', true)], voiceIds: [note.id] })).json;
    expect((await call('GET', `/api/voice?matchId=${m.id}`)).json.map((n: any) => n.id)).toEqual([note.id]);
    const audio = await app.request(`/api/voice/${note.id}/audio`);
    expect(audio.headers.get('content-type')).toBe('audio/webm');
    expect([...new Uint8Array(await audio.arrayBuffer())]).toEqual([1, 2, 3, 4]);
    expect((await call('GET', `/api/notes/matchup?deck=${o.deck.id}&opp=${m.bDeckId}`)).json[0].voice).toHaveLength(1);
    expect((await call('DELETE', `/api/voice/${note.id}`)).status).toBe(200);
    expect(readdirSync(voiceDir)).toEqual([]);
    // Deleting a match deletes its recordings.
    const n2 = await (await app.request(`/api/voice?game=0&matchId=${m.id}`, { method: 'POST', headers: { 'content-type': 'audio/mp4' }, body: new Uint8Array([9]) })).json();
    expect(readdirSync(voiceDir)).toEqual([`${n2.id}.m4a`]);
    await call('DELETE', `/api/matches/${m.id}`);
    expect(readdirSync(voiceDir)).toEqual([]);
  });

  it('rejects oversized uploads without a length header', async () => {
    const big = new ReadableStream({ start(c) { for (let i = 0; i < 27; i++) c.enqueue(new Uint8Array(1024 * 1024)); c.close(); } });
    const res = await app.request('/api/voice', { method: 'POST', headers: { 'content-type': 'audio/webm' }, body: big, duplex: 'half' } as RequestInit);
    expect(res.status).toBe(413);
    expect(readdirSync(voiceDir)).toEqual([]);
  });

  it('rejects non-audio and empty uploads', async () => {
    expect((await app.request('/api/voice', { method: 'POST', headers: { 'content-type': 'text/plain' }, body: 'hi' })).status).toBe(400);
    expect((await app.request('/api/voice', { method: 'POST', headers: { 'content-type': 'audio/webm' }, body: new Uint8Array() })).status).toBe(400);
  });

  it('is off without a voice folder', async () => {
    app = createApp({ store: new Store(':memory:'), cards });
    expect((await call('GET', '/api/meta')).json.voice).toBe(false);
    expect((await app.request('/api/voice', { method: 'POST', headers: { 'content-type': 'audio/webm' }, body: new Uint8Array([1]) })).status).toBe(503);
  });
});

describe('card mentions', () => {
  const ms = cardMatchers(['Preacher of the Schism', 'Ral, Monsoon Mage', 'Cut Down', 'Sheoldred, the Apocalypse', 'Sheoldred\'s Edict', 'Fire // Ice', 'Bloodtithe Harvester']);
  const found = (t: string) => [...findMentions(t, ms).keys()];
  it('finds full names and unambiguous short names', () => {
    expect(found('preacher is fairly important postboard')).toEqual(['Preacher of the Schism']);
    expect(found('Ral is definitely a problem')).toEqual(['Ral, Monsoon Mage']);
    expect(found('I should have held up cut down')).toEqual(['Cut Down']);
    expect(found('boarded in 2 preachers')).toEqual(['Preacher of the Schism']);
    expect(found('Fire got them')).toEqual(['Fire // Ice']);
  });
  it('skips short names two cards share and words inside other words', () => {
    expect(found('sheoldred was great')).toEqual(['Sheoldred, the Apocalypse']); // the part before the comma
    expect(found('my opponent preached')).toEqual([]);
    expect(found('bloodtithe harvester and the harvester')).toEqual(['Bloodtithe Harvester']);
  });
});
