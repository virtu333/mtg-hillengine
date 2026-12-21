/** The card whose picture stands for a deck: the one a teammate picked, or the most telling card in its list. */
import type { CardInfo } from './cards.ts';
import type { Entry } from './decklist.ts';
import type { Deck } from './model.ts';

const words = (s: string) => s.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').split(/[^a-z]+/).filter((w) => w.length > 3);
/** Words in deck names that say colors or a plan, not a card. */
const PLAIN = new Set(['mono', 'white', 'blue', 'black', 'green', 'control', 'aggro', 'midrange', 'combo', 'ramp', 'tempo', 'azorius', 'dimir', 'rakdos', 'gruul', 'selesnya', 'orzhov', 'izzet', 'golgari', 'boros', 'simic', 'jund', 'jeskai', 'esper', 'grixis', 'naya', 'bant', 'abzan', 'mardu', 'sultai', 'temur']);

export function deckArt(deck: Pick<Deck, 'name' | 'art'>, main: Entry[], find: (name: string) => CardInfo | undefined): { name: string; image: string } | undefined {
  const chosen = deck.art ? find(deck.art) : undefined;
  if (chosen?.image) return { name: chosen.name, image: chosen.image };
  const named = words(deck.name).filter((w) => !PLAIN.has(w));
  let best: { score: number; card: CardInfo } | undefined;
  for (const e of main) {
    const card = find(e.name);
    if (!card?.image || /\bBasic\b/.test(card.typeLine)) continue;
    const t = card.typeLine;
    const score = e.qty
      * (/\bLand\b/.test(t) ? 0.1 : 1)
      * (/Creature|Planeswalker/.test(t) ? 1.5 : 1)
      * (/Legendary|Planeswalker/.test(t) ? 1.3 : 1)
      * (card.colors.length > 1 ? 1.2 : 1)
      * (1 + Math.min(card.cmc, 7) / 10)
      // "Azorius Momo" is about Momo, Friendly Flier.
      * (words(card.name).some((w) => named.includes(w)) ? 20 : 1);
    if (!best || score > best.score) best = { score, card };
  }
  return best && { name: best.card.name, image: best.card.image! };
}
