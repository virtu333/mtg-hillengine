import { existsSync, readFileSync } from 'node:fs';
import { CardIndex, type CardDb } from '../shared/cards.ts';

export function loadCards(file: string): CardIndex {
  if (!existsSync(file)) {
    console.warn(`No card database at ${file}. Run "npm run cards:sync". Legality checks will flag every card.`);
    return new CardIndex({ updatedAt: '', cards: [] });
  }
  return new CardIndex(JSON.parse(readFileSync(file, 'utf8')) as CardDb);
}
