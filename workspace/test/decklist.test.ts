import { describe, expect, it } from 'vitest';
import { canonicalDeck, diffDecks, exportArena, exportMtgo, parseDecklist, resolveNames, count } from '../shared/decklist.ts';
import { checkDeck } from '../shared/legality.ts';
import { cards, izzet } from './fixtures.ts';

describe('parseDecklist', () => {
  it('reads an Arena export with set codes, companion and sideboard', () => {
    const p = parseDecklist(`Companion\n1 Lurrus of the Dream-Den (IKO) 226\n\nDeck\n4 Lightning Strike (M19) 152\n2 Fire /// Ice (MH2) 290\n\nSideboard\n3 Negate (M20) 69\n`);
    expect(p.main).toEqual([{ name: 'Lightning Strike', qty: 4 }, { name: 'Fire // Ice', qty: 2 }]);
    expect(p.side).toEqual([{ name: 'Negate', qty: 3 }, { name: 'Lurrus of the Dream-Den', qty: 1 }]);
    expect(p.companion).toBe('Lurrus of the Dream-Den');
    expect(p.unreadable).toEqual([]);
  });

  it('does not double the companion when Arena also lists it in the sideboard', () => {
    const p = parseDecklist('Companion\n1 Lurrus of the Dream-Den\n\nDeck\n4 Opt\n\nSideboard\n1 Lurrus of the Dream-Den\n');
    expect(p.side).toEqual([{ name: 'Lurrus of the Dream-Den', qty: 1 }]);
  });

  it('reads MTGO text with a blank line before the sideboard', () => {
    const p = parseDecklist(izzet);
    expect(count(p.main)).toBe(60);
    expect(count(p.side)).toBe(15);
  });

  it('reads SB: prefixes and "4x" counts, and merges repeats', () => {
    const p = parseDecklist('4x Opt\n2 Opt\nSB: 2 Negate\n');
    expect(p.main).toEqual([{ name: 'Opt', qty: 6 }]);
    expect(p.side).toEqual([{ name: 'Negate', qty: 2 }]);
  });

  it('reports lines it cannot read', () => {
    expect(parseDecklist('Opt\n4 Opt').unreadable).toEqual(['Opt']);
  });
});

describe('resolveNames', () => {
  it('fixes case, accents and double-faced front names', () => {
    const r = resolveNames({ main: [{ name: 'lightning strike', qty: 4 }, { name: 'Jotun Grunt', qty: 1 }, { name: 'Delver of Secrets', qty: 4 }], side: [] }, cards);
    expect(r.main.map((e) => e.name)).toEqual(['Lightning Strike', 'Jötun Grunt', 'Delver of Secrets // Insectile Aberration']);
    expect(r.unknown).toEqual([]);
  });
  it('reads split cards however a site writes the slashes', () => {
    for (const name of ['Fire/Ice', 'Fire / Ice', 'Fire // Ice', 'Fire///Ice', 'fire/ice']) {
      expect(resolveNames(parseDecklist(`2 ${name}`), cards)).toMatchObject({ main: [{ name: 'Fire // Ice', qty: 2 }], unknown: [] });
    }
  });
  it('lists unknown names', () => {
    expect(resolveNames({ main: [{ name: 'Not A Card', qty: 1 }], side: [] }, cards).unknown).toEqual(['Not A Card']);
  });
});

describe('export and hashing', () => {
  const lists = { main: [{ name: 'Lightning Strike', qty: 4 }, { name: 'Fire // Ice', qty: 1 }], side: [{ name: 'Negate', qty: 2 }] };
  it('round-trips through MTGO and Arena text', () => {
    for (const text of [exportMtgo(lists), exportArena(lists, cards)]) {
      const back = resolveNames(parseDecklist(text), cards);
      expect(canonicalDeck(back)).toBe(canonicalDeck(lists));
    }
  });
  it('writes Arena set codes when known', () => {
    expect(exportArena(lists, cards)).toContain('4 Lightning Strike (M19) 152');
    expect(exportArena(lists, cards)).toContain('1 Fire /// Ice');
  });
  it('ignores order and case in the canonical form', () => {
    const shuffled = { main: [{ name: 'fire // ice', qty: 1 }, { name: 'Lightning Strike', qty: 2 }, { name: 'Lightning Strike', qty: 2 }], side: [{ name: 'Negate', qty: 2 }] };
    expect(canonicalDeck(shuffled)).toBe(canonicalDeck(lists));
  });
});

describe('diffDecks', () => {
  it('reports count changes per zone', () => {
    const a = { main: [{ name: 'Opt', qty: 4 }, { name: 'Play with Fire', qty: 2 }], side: [] };
    const b = { main: [{ name: 'Opt', qty: 4 }, { name: 'Lightning Strike', qty: 2 }], side: [{ name: 'Negate', qty: 1 }] };
    expect(diffDecks(a, b)).toEqual([
      { name: 'Lightning Strike', before: 0, after: 2, zone: 'main' },
      { name: 'Play with Fire', before: 2, after: 0, zone: 'main' },
      { name: 'Negate', before: 0, after: 1, zone: 'side' },
    ]);
  });
});

describe('checkDeck', () => {
  const lists = resolveNames(parseDecklist(izzet), cards);
  it('passes a legal 60/15', () => {
    expect(checkDeck(lists, 'standard', cards)).toEqual([]);
  });
  it('catches size, copies across main and side, bans and format legality', () => {
    const bad = { main: [{ name: 'Opt', qty: 3 }, { name: 'Oko, Thief of Crowns', qty: 1 }, { name: 'Fire // Ice', qty: 1 }, { name: 'Island', qty: 30 }], side: [{ name: 'Opt', qty: 2 }, { name: 'Negate', qty: 14 }] };
    const msgs = checkDeck(bad, 'standard', cards).map((i) => i.message);
    expect(msgs).toContain('Main deck has 35 cards; Standard needs at least 60.');
    expect(msgs).toContain('Sideboard has 16 cards; the limit is 15.');
    expect(msgs).toContain('5 copies of Opt; the limit is 4.');
    expect(msgs).toContain('14 copies of Negate; the limit is 4.');
    expect(msgs).toContain('Oko, Thief of Crowns is banned in Standard.');
    expect(msgs).toContain('Fire // Ice is not legal in Standard.');
    expect(msgs.some((m) => m.includes('Island'))).toBe(false);
  });
  it('honors "any number" and "up to seven" cards', () => {
    const l = { main: [{ name: 'Relentless Rats', qty: 30 }, { name: 'Seven Dwarves', qty: 7 }, { name: 'Island', qty: 23 }], side: [] };
    expect(checkDeck(l, 'modern', cards).filter((i) => i.message.includes('copies'))).toEqual([]);
    l.main[1].qty = 8;
    expect(checkDeck(l, 'modern', cards).map((i) => i.message)).toContain('8 copies of Seven Dwarves; the limit is 7.');
  });
  it('allows any copies in Limited with a 40-card minimum', () => {
    const l = { main: [{ name: 'Opt', qty: 6 }, { name: 'Island', qty: 34 }], side: [{ name: 'Negate', qty: 30 }] };
    expect(checkDeck(l, 'limited', cards)).toEqual([]);
  });
});
