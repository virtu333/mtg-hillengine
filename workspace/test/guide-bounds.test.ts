import { describe, expect, it } from 'vitest';
import { compileGuide, type GuideBranch } from '../shared/guide.ts';
import { FORMATS } from '../shared/legality.ts';
import type { DeckLists, Entry } from '../shared/decklist.ts';

// The six pool cases from the Hill next-release spec, section 5.
const standard = { minMain: FORMATS.standard.minMain, maxSide: FORMATS.standard.maxSide };
const limited = { minMain: FORMATS.limited.minMain, maxSide: FORMATS.limited.maxSide };
const unknown = (ins: Entry[], outs: Entry[]): GuideBranch => ({ id: 'u', opponent: 'unknown', side: 'either', ins, outs });
const errors = (r: ReturnType<typeof compileGuide>) => r.branches[0].issues.filter((i) => i.level === 'error').map((i) => i.message);

// 61 main / 15 side, like the Mono-Red seed.
const red: DeckLists = {
  main: [{ name: 'Mountain', qty: 21 }, { name: 'Monastery Swiftspear', qty: 4 }, { name: 'Shock', qty: 36 }],
  side: [{ name: 'Abrade', qty: 4 }, { name: 'Lithomantic Barrage', qty: 4 }, { name: 'Duress', qty: 7 }],
};
// 60 / 15.
const sixty: DeckLists = { main: [{ name: 'Mountain', qty: 20 }, { name: 'Shock', qty: 40 }], side: [{ name: 'Abrade', qty: 15 }] };

describe('guide bounds', () => {
  it('61/15 to 60/16 is an error: the sideboard is over the limit', () => {
    const r = compileGuide(red, [unknown([], [{ name: 'Mountain', qty: 1 }])], standard);
    expect(r.ok).toBe(false);
    expect(r.branches[0].size).toBe(60);
    expect(r.branches[0].sideSize).toBe(16);
    expect(errors(r)).toEqual(['Leaves 16 cards in the sideboard; the limit is 15. Bring in 1 more or take out 1 fewer.']);
  });
  it('61/15 swapping one for one is fine', () => {
    const r = compileGuide(red, [unknown([{ name: 'Abrade', qty: 1 }], [{ name: 'Mountain', qty: 1 }])], standard);
    expect(r.ok).toBe(true);
    expect([r.branches[0].size, r.branches[0].sideSize]).toEqual([61, 15]);
  });
  it('60/15 to 61/14 is fine, with a size notice', () => {
    const r = compileGuide(sixty, [unknown([{ name: 'Abrade', qty: 1 }], [])], standard);
    expect(r.ok).toBe(true);
    expect(r.branches[0].issues.map((i) => i.level)).toEqual(['warning']);
  });
  it('60/15 to 59/16 explains both size problems', () => {
    const r = compileGuide(sixty, [unknown([], [{ name: 'Shock', qty: 1 }])], standard);
    expect(r.ok).toBe(false);
    expect(errors(r)).toEqual([
      'Leaves 59 cards in the deck; the minimum is 60.',
      'Leaves 16 cards in the sideboard; the limit is 15. Bring in 1 more or take out 1 fewer.',
    ]);
  });
  it('rejects a card from outside the registered 75', () => {
    const r = compileGuide(sixty, [unknown([{ name: 'Negate', qty: 1 }], [{ name: 'Shock', qty: 1 }])], standard);
    expect(r.ok).toBe(false);
    expect(errors(r)).toContain("Brings in Negate, which isn't in the sideboard.");
  });
  it('Limited keeps its own bounds: 40/20 from a 60-card pool', () => {
    const pool: DeckLists = { main: [{ name: 'Mountain', qty: 17 }, { name: 'Shock', qty: 23 }], side: [{ name: 'Abrade', qty: 20 }] };
    const r = compileGuide(pool, [unknown([{ name: 'Abrade', qty: 5 }], [{ name: 'Shock', qty: 5 }])], limited);
    expect(r.ok).toBe(true);
    expect([r.branches[0].size, r.branches[0].sideSize]).toEqual([40, 20]);
  });
  it('counts a companion once: it sits in the sideboard list only', () => {
    const withCompanion: DeckLists = { main: sixty.main, side: [{ name: 'Abrade', qty: 14 }, { name: 'Lurrus of the Dream-Den', qty: 1 }], companion: 'Lurrus of the Dream-Den' };
    const r = compileGuide(withCompanion, [unknown([], [])], standard);
    expect(r.ok).toBe(true);
    expect(r.branches[0].sideSize).toBe(15);
  });
});

describe('the Mono-Red seed list (61/15)', () => {
  it('cannot freeze a guide that only takes out a Mountain', async () => {
    const { readFileSync } = await import('node:fs');
    const { parseDecklist, count } = await import('../shared/decklist.ts');
    const lists = parseDecklist(readFileSync(new URL('../seed/decks/mono-red-aggro.txt', import.meta.url), 'utf8'));
    expect([count(lists.main), count(lists.side)]).toEqual([61, 15]);
    const r = compileGuide(lists, [unknown([], [{ name: 'Mountain', qty: 1 }])], standard);
    expect(r.ok).toBe(false);
  });
});
