import { CardIndex, type CardInfo } from '../shared/cards.ts';

const c = (name: string, extra: Partial<CardInfo> = {}): CardInfo => ({
  name, manaCost: '', cmc: 0, typeLine: 'Instant', colors: [], colorIdentity: [],
  legal: { standard: 'legal', pioneer: 'legal', modern: 'legal' }, ...extra,
});

export const cards = new CardIndex({
  updatedAt: '2026-12-12',
  cards: [
    c('Lightning Strike', { set: 'M19', collectorNumber: '152' }),
    c('Opt'), c('Negate'), c('Abrade'), c('Monastery Swiftspear'), c('Play with Fire'),
    c('Island', { typeLine: 'Basic Land — Island' }), c('Mountain', { typeLine: 'Basic Land — Mountain' }),
    c('Fire // Ice', { legal: { standard: 'not_legal', modern: 'legal' } }),
    c('Delver of Secrets // Insectile Aberration'),
    c('Relentless Rats', { copyLimit: 'any' }),
    c('Seven Dwarves', { copyLimit: 7 }),
    c('Oko, Thief of Crowns', { legal: { standard: 'banned', modern: 'banned' } }),
    c('Lurrus of the Dream-Den'),
    c('Jötun Grunt'),
  ],
});

/** A legal 60/15 Standard list in MTGO text. */
export const izzet = [
  '4 Monastery Swiftspear', '4 Lightning Strike', '4 Opt', '4 Play with Fire', '22 Island', '22 Mountain',
  '', '4 Negate', '4 Abrade', '7 Island',
].join('\n');
