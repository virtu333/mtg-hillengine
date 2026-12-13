/** Slim card record kept by the workspace. Built from Scryfall's Oracle Cards bulk file. */
export interface CardInfo {
  /** Full Oracle name, e.g. "Fire // Ice". */
  name: string;
  manaCost: string;
  cmc: number;
  typeLine: string;
  colors: string[];
  colorIdentity: string[];
  /** Scryfall legality strings by format: legal, not_legal, banned, restricted. */
  legal: Partial<Record<FormatId, Legality>>;
  /** Copy limit override from Oracle text: "any" for "any number", or a number (e.g. 7). */
  copyLimit?: 'any' | number;
  /** Small image URL for previews, if Scryfall has one. */
  image?: string;
  /** Set code and collector number of Scryfall's chosen printing, for Arena export. */
  set?: string;
  collectorNumber?: string;
}

export type FormatId = 'standard' | 'pioneer' | 'modern';
export type Legality = 'legal' | 'not_legal' | 'banned' | 'restricted';

export interface CardDb {
  /** ISO date the source file was published. */
  updatedAt: string;
  cards: CardInfo[];
}

export const BASIC_LANDS = new Set([
  'Plains', 'Island', 'Swamp', 'Mountain', 'Forest', 'Wastes',
  'Snow-Covered Plains', 'Snow-Covered Island', 'Snow-Covered Swamp',
  'Snow-Covered Mountain', 'Snow-Covered Forest', 'Snow-Covered Wastes',
]);

/** Lookup key: lowercase, unify split-card separators, strip accents and punctuation spacing. */
export function cardKey(name: string): string {
  return name
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/\s*\/{2,3}\s*/g, ' // ')
    .replace(/[’‘]/g, "'")
    .replace(/\s+/g, ' ')
    .trim();
}

export class CardIndex {
  private byKey = new Map<string, CardInfo>();
  constructor(readonly db: CardDb) {
    for (const c of db.cards) {
      this.byKey.set(cardKey(c.name), c);
      // Let the front face alone resolve too ("Fire" for "Fire // Ice" stays ambiguous for split cards,
      // but double-faced cards are usually written by front face).
      if (c.name.includes(' // ')) {
        const front = cardKey(c.name.split(' // ')[0]);
        if (!this.byKey.has(front)) this.byKey.set(front, c);
      }
    }
  }
  get(name: string): CardInfo | undefined {
    return this.byKey.get(cardKey(name));
  }
  /** Prefix search for autocomplete. */
  search(q: string, limit = 10): CardInfo[] {
    const k = cardKey(q);
    if (!k) return [];
    const out: CardInfo[] = [];
    for (const c of this.db.cards) {
      if (cardKey(c.name).includes(k)) out.push(c);
      if (out.length >= limit) break;
    }
    return out;
  }
}
