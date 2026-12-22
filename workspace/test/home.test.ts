import { describe, expect, it } from 'vitest';
import { buildHome } from '../shared/home.ts';
import { deckArt } from '../shared/deckArt.ts';
import { CardIndex, type CardInfo } from '../shared/cards.ts';
import { createApp } from '../server/app.ts';
import { Store } from '../server/store.ts';
import { cards, izzet } from './fixtures.ts';
import type { TourEvent } from '../shared/events.ts';
import type { Deck, DeckVersion, Match, Session } from '../shared/model.ts';

const event = (id: string, start: string, x: Partial<TourEvent> = {}): TourEvent => ({ id, name: id, start, end: start, kind: 'national', format: 'standard', place: '', entry: 'open', notes: '', people: {}, createdAt: '', updatedAt: '', ...x });
const decks = [{ id: 'd1', name: 'Momo' }, { id: 'd2', name: 'Landfall' }].map((d) => ({ ...d, format: 'standard', kind: 'ours', createdAt: '' }) as Deck);
const versions = [{ id: 'v1', deckId: 'd1' }] as DeckVersion[];
const session = (id: string, date: string) => ({ id, title: id, date, mode: 'counted', notes: '', createdAt: '' }) as Session;
const match = (id: string, sessionId: string, x: Partial<Match> = {}): Match => ({ id, sessionId, format: 'standard', aVersionId: 'v1', bDeckId: 'd2', games: [{ number: 1, aOnPlay: true, winner: 'a' }, { number: 2, aOnPlay: false, winner: 'b' }, { number: 3, aOnPlay: true, winner: 'a' }], complete: true, source: 'manual', notes: '', tags: [], createdAt: `2026-12-20T00:00:0${id.length}Z`, ...x });
const home = (x: { events?: TourEvent[]; matches?: Match[]; sessions?: Session[]; today?: string; format?: string }) =>
  buildHome({ events: [], matches: [], sessions: [], versions, decks, format: 'standard', today: '2026-12-21', ...x });

describe('the Home page', () => {
  it('leads with the event the team is testing for, over a sooner one people are going to', () => {
    const h = home({ events: [event('rcq', '2027-01-03', { people: { Ben: 'going' } }), event('st-louis', '2027-01-22', { target: true }), event('empty', '2027-01-05'), event('modern', '2027-01-04', { format: 'modern', target: true })] });
    expect(h.event?.id).toBe('st-louis');
    expect(h.before.map((e) => e.id)).toEqual(['rcq']);
  });

  it('falls back to the next event someone is going to, and to none', () => {
    expect(home({ events: [event('empty', '2027-01-02'), event('rcq', '2027-01-03', { people: { Ben: 'maybe' } })] }).event?.id).toBe('rcq');
    expect(home({ events: [event('past', '2026-12-20', { target: true })] }).event).toBeUndefined();
  });

  it('keeps showing an event that runs over several days until it ends', () => {
    const e = event('st-louis', '2026-12-20', { end: '2026-12-22', target: true });
    expect(home({ events: [e] }).event?.id).toBe('st-louis');
    expect(home({ events: [e], today: '2026-12-23' }).event).toBeUndefined();
  });

  it("counts finished matches in the format by the day they were played, inside the event's testing window", () => {
    const h = home({
      events: [event('st-louis', '2027-01-22', { target: true, testingFrom: '2026-12-01' })],
      sessions: [session('early', '2026-11-30'), session('s1', '2026-12-10'), session('s2', '2026-12-19')],
      matches: [match('a', 'early'), match('b', 's1'), match('cc', 's2'), match('ddd', 's2'), match('e', 's2', { complete: false }), match('f', 's2', { format: 'modern' })],
    });
    expect(h.days).toEqual({ from: '2026-12-01', counts: { '2026-12-10': 1, '2026-12-19': 2 }, total: 3 });
    expect(h.latest.map((m) => m.id)).toEqual(['ddd', 'cc', 'b', 'a']);
    expect(h.latest[0]).toMatchObject({ a: 'Momo', b: 'Landfall', result: 'a', aWins: 2, bWins: 1, date: '2026-12-19' });
  });

  it('looks back a month when a testing window has only just opened', () => {
    expect(home({ events: [event('far', '2027-04-01', { target: true })] }).days.from).toBe('2026-11-21');
  });
});

describe("a deck's picture", () => {
  const card = (name: string, typeLine: string, cmc: number, colors: string[] = ['U'], image: string | undefined = `${name}.jpg`): CardInfo => ({ name, typeLine, cmc, colors, colorIdentity: colors, manaCost: '', legal: {}, image });
  const index = new CardIndex({ updatedAt: '', cards: [card('Momo, Friendly Flier', 'Legendary Creature', 1), card('Big Dragon', 'Creature', 6, ['R', 'G']), card('Island', 'Basic Land — Island', 0, []), card('Faceless', 'Creature', 9, ['U', 'B'], '')] });
  const find = (n: string) => index.get(n);
  const list = [{ qty: 20, name: 'Island' }, { qty: 4, name: 'Big Dragon' }, { qty: 2, name: 'Momo, Friendly Flier' }, { qty: 4, name: 'Faceless' }, { qty: 4, name: 'Not a card' }];
  it('is the card the deck is named after', () => { expect(deckArt({ name: 'Azorius Momo' }, list, find)?.name).toBe('Momo, Friendly Flier'); });
  it('is otherwise a main card that has a picture, never a basic land', () => { expect(deckArt({ name: 'Gruul Midrange' }, list, find)?.name).toBe('Big Dragon'); expect(deckArt({ name: 'X' }, [{ qty: 60, name: 'Island' }], find)).toBeUndefined(); });
  it('is the card a teammate picked, as long as it exists', () => {
    expect(deckArt({ name: 'Azorius Momo', art: 'Big Dragon' }, list, find)?.name).toBe('Big Dragon');
    expect(deckArt({ name: 'Azorius Momo', art: 'Gone' }, list, find)?.name).toBe('Momo, Friendly Flier');
  });
});

describe('changing a deck\'s picture', () => {
  it('keeps the chosen card, refuses one without art, and goes back to its own choice', async () => {
    // The fixture's cards, with art for all but Opt.
    const pictured = new CardIndex({ updatedAt: '', cards: ['Monastery Swiftspear', 'Lightning Strike', 'Opt', 'Play with Fire', 'Island', 'Mountain', 'Negate', 'Abrade'].map((n) => ({ ...cards.get(n)!, image: n === 'Opt' ? undefined : `https://cards.test/${n}.jpg` })) });
    const app = createApp({ store: new Store(':memory:'), cards: pictured });
    const send = async (method: string, url: string, body?: unknown) => {
      const res = await app.request(url, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
      return { status: res.status, json: await res.json() as any };
    };
    const deckId = (await send('POST', '/api/decks', { name: 'Izzet Lessons', text: izzet })).json.deck.id;
    const picture = async () => (await send('GET', `/api/decks/${deckId}`)).json.picture?.name;
    const own = await picture();
    expect(own).toBeTruthy();
    expect(own).not.toBe('Abrade');
    expect((await send('PATCH', `/api/decks/${deckId}`, { art: 'Opt' })).status).toBe(400);
    expect((await send('PATCH', `/api/decks/${deckId}`, { art: 'Abrade' })).status).toBe(200);
    expect(await picture()).toBe('Abrade');
    await send('PATCH', `/api/decks/${deckId}`, { art: null });
    expect(await picture()).toBe(own);
  });
});
