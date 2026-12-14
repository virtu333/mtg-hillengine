import { describe, expect, it } from 'vitest';
import { applyBranch, compileGuide, transition, type GuideBranch } from '../shared/guide.ts';
import { matchesForHalfWidth, wilson } from '../shared/stats.ts';
import { parseDecklist } from '../shared/decklist.ts';
import { izzet } from './fixtures.ts';

const lists = parseDecklist(izzet);
const br = (p: Partial<GuideBranch>): GuideBranch => ({ id: Math.random().toString(36), opponent: 'Golgari', side: 'either', ins: [], outs: [], ...p });

describe('compileGuide', () => {
  it('accepts a clean guide', () => {
    const r = compileGuide(lists, [
      br({ side: 'draw', ins: [{ name: 'Abrade', qty: 3 }], outs: [{ name: 'Opt', qty: 3 }] }),
      br({ side: 'play', ins: [{ name: 'Negate', qty: 2 }], outs: [{ name: 'Play with Fire', qty: 2 }] }),
      br({ opponent: 'unknown' }),
    ]);
    expect(r.ok).toBe(true);
    expect(r.branches[0].size).toBe(60);
  });
  it('requires an unknown-opponent branch', () => {
    expect(compileGuide(lists, []).issues[0].message).toMatch(/unknown opponent/);
  });
  it('blocks cards not in the 75 and counts beyond what is there', () => {
    const r = compileGuide(lists, [br({ opponent: 'unknown', ins: [{ name: 'Negate', qty: 5 }, { name: 'Duress', qty: 1 }], outs: [{ name: 'Opt', qty: 6 }] })]);
    const msgs = r.branches[0].issues.map((i) => i.message);
    expect(msgs).toContain('Brings in 5 Negate; the sideboard has 4.');
    expect(msgs).toContain("Brings in Duress, which isn't in the sideboard.");
    expect(msgs).toContain('Takes out 6 Opt; the main deck has 4.');
    expect(r.ok).toBe(false);
  });
  it('flags overlapping branches and conditions without a fallback', () => {
    const r = compileGuide(lists, [br({ side: 'either' }), br({ side: 'draw' }), br({ opponent: 'Azorius', condition: 'saw Stroke' }), br({ opponent: 'unknown' })]);
    const msgs = r.issues.map((i) => i.message).join('\n');
    expect(msgs).toMatch(/cover the same games/);
    expect(msgs).toMatch(/no fallback/);
  });
  it('warns when the deck size changes and errors below 60', () => {
    const r = compileGuide(lists, [br({ opponent: 'unknown', outs: [{ name: 'Opt', qty: 1 }] })]);
    expect(r.branches[0].issues.map((i) => i.level)).toEqual(['error', 'error', 'warning']);
  });
});

describe('transition', () => {
  it('gives the swap from one post-board deck straight to another', () => {
    const g2 = { ins: [{ name: 'Abrade', qty: 3 }], outs: [{ name: 'Opt', qty: 3 }] };
    const g3 = { ins: [{ name: 'Abrade', qty: 3 }, { name: 'Negate', qty: 1 }], outs: [{ name: 'Opt', qty: 2 }, { name: 'Lightning Strike', qty: 2 }] };
    const t = transition(lists, g2, g3);
    expect(t.ins).toEqual([{ name: 'Opt', qty: 1 }, { name: 'Negate', qty: 1 }]);
    expect(t.outs).toEqual([{ name: 'Lightning Strike', qty: 2 }]);
    expect(applyBranch(lists, g3).reduce((n, e) => n + e.qty, 0)).toBe(60);
  });
});

describe('stats', () => {
  it('matches known Wilson intervals', () => {
    const w = wilson(8, 14);
    expect(w.lo).toBeCloseTo(0.326, 2);
    expect(w.hi).toBeCloseTo(0.786, 2);
    expect(wilson(0, 0).lo).toBe(0);
  });
  it('matches the spec table for sample sizes', () => {
    expect(matchesForHalfWidth(0.02)).toBe(2401);
    expect(matchesForHalfWidth(0.01)).toBe(9604);
  });
});
