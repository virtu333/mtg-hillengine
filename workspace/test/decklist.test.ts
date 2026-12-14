import { describe, expect, it } from 'vitest';
import { groupEntries, groupOf, imageUrl, manaSymbols } from '../web/decklist.tsx';
import type { CardInfo } from '../shared/cards.ts';

const card = (name: string, typeLine: string, cmc = 0, manaCost = ''): CardInfo => ({ name, typeLine, cmc, manaCost, colors: [], colorIdentity: [], legal: {} });

describe('decklist grouping', () => {
  it('groups by front-face type', () => {
    expect(groupOf(card('Dryad Arbor', 'Land Creature — Forest Dryad'))).toBe('Lands');
    expect(groupOf(card('Ornithopter', 'Artifact Creature — Thopter'))).toBe('Creatures');
    expect(groupOf(card('Fell the Profane // Fell Mire', 'Sorcery // Land'))).toBe('Sorceries');
    expect(groupOf(card('Bitterblossom', 'Kindred Enchantment — Faerie'))).toBe('Enchantments');
    expect(groupOf(undefined)).toBe('Other');
  });
  it('orders groups like decklist sites and sorts by mana value', () => {
    const cards = { A: card('A', 'Land'), B: card('B', 'Instant', 2), C: card('C', 'Creature — Elf', 3), D: card('D', 'Creature — Elf', 1) };
    const g = groupEntries([{ name: 'A', qty: 4 }, { name: 'B', qty: 2 }, { name: 'C', qty: 1 }, { name: 'D', qty: 3 }], cards);
    expect(g.map((x) => [x.name, x.n])).toEqual([['Creatures', 4], ['Instants', 2], ['Lands', 4]]);
    expect(g[0].entries.map((e) => e.name)).toEqual(['D', 'C']);
  });
});

describe('mana symbols', () => {
  it('maps costs to mana-font classes', () => {
    expect(manaSymbols('{2}{W}{U}')).toEqual(['2', 'w', 'u']);
    expect(manaSymbols('{X}{W/U}{2/B}{G/P}{G/U/P}')).toEqual(['x', 'wu', '2b', 'gp', 'gup']);
    expect(manaSymbols('{1}{R} // {2}{G}')).toEqual(['1', 'r']);
    expect(manaSymbols('')).toEqual([]);
  });
  it('builds the larger Scryfall image URL', () => {
    expect(imageUrl({ ...card('A', 'Land'), image: 'https://cards.scryfall.io/small/front/0/0/x.jpg?1' })).toBe('https://cards.scryfall.io/normal/front/0/0/x.jpg?1');
  });
});
