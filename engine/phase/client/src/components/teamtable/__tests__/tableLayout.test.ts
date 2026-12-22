import fc from "fast-check";
import { describe, expect, it } from "vitest";

import { movedTooRecently, pressedLast, rememberPress, stampMoves, type SettleMemory } from "../settle.ts";
import { BACK_TILE, FRONT_TILE, type Fight, type Spot, combatLanes, fitRow, rowTop } from "../tableLayout.ts";

const EPS = 0.01;

/** Two front rows of creatures on a table `width` wide, and a legal set of attacks and blocks between them. */
const fightArb = fc
  .record({
    width: fc.integer({ min: 300, max: 1100 }),
    attacking: fc.integer({ min: 1, max: 24 }),
    defending: fc.integer({ min: 0, max: 24 }),
    nearAttacks: fc.boolean(),
  })
  .chain((shape) =>
    fc.record({
      shape: fc.constant(shape),
      attacks: fc.array(fc.boolean(), { minLength: shape.attacking, maxLength: shape.attacking }),
      // Each defender blocks nothing, one attacker, or (now and then) several.
      blocks: fc.array(fc.array(fc.nat({ max: shape.attacking - 1 }), { maxLength: 3 }), { minLength: shape.defending, maxLength: shape.defending }),
      peeks: fc.array(fc.integer({ min: 0, max: 2 }), { minLength: shape.defending, maxLength: shape.defending }),
    }),
  )
  .map(({ shape: { width, attacking, defending, nearAttacks }, attacks, blocks, peeks }) => {
    const spots = new Map<number, Spot>();
    const row = (n: number, first: number, near: boolean) => {
      const fit = fitRow(Array<number>(n).fill(0), width, FRONT_TILE);
      fit.x.forEach((x, i) => spots.set(first + i, { x, y: rowTop(near, true, fit.height), w: fit.tile, h: fit.height, peek: near && !nearAttacks ? (peeks[i] ?? 0) * 23 : 0, near }));
    };
    row(attacking, 100, nearAttacks);
    row(defending, 200, !nearAttacks);
    const attackers = attacks.flatMap((a, i) => (a ? [100 + i] : []));
    const fight: Fight = {
      attackers,
      blocks: blocks.flatMap((of, i) => [...new Set(of)].filter((a) => attacks[a]).map((a): [number, number] => [200 + i, 100 + a])),
    };
    return { width, spots, fight };
  });

describe("a row of permanents", () => {
  it("stays inside its width and in order, whatever is in it", () => {
    fc.assert(
      fc.property(
        fc.array(fc.integer({ min: 0, max: 40 }), { minLength: 1, maxLength: 30 }),
        fc.integer({ min: 400, max: 1100 }),
        fc.constantFrom(FRONT_TILE, BACK_TILE),
        fc.nat({ max: 30 }),
        (fans, width, size, breakAt) => {
          const fit = fitRow(fans, width, size, breakAt);
          expect(fit.tile).toBeGreaterThanOrEqual(size.min);
          expect(fit.tile).toBeLessThanOrEqual(size.max);
          for (let i = 1; i < fans.length; i++) {
            // Every card keeps a part of itself to see and click.
            expect(fit.x[i] - fit.x[i - 1]).toBeGreaterThan(fit.tile * 0.25);
          }
          // Up to a dozen single cards always fit.
          if (fans.length <= 12 && fans.every((f) => f === 0)) {
            expect(fit.x[0]).toBeGreaterThanOrEqual(-EPS);
            expect(fit.x[fans.length - 1] + fit.tile).toBeLessThanOrEqual(width + EPS);
          }
        },
      ),
    );
  });
});

describe("where creatures stand in combat", () => {
  it("moves exactly the attackers and their blockers, inside the table, facing each other over one line", () => {
    fc.assert(
      fc.property(fightArb, ({ width, spots, fight }) => {
        const lanes = combatLanes(spots, fight, width);
        const inFight = new Set([...fight.attackers, ...fight.blocks.map(([b]) => b)]);
        expect(new Set(lanes.keys())).toEqual(inFight);
        const at = (id: number) => {
          const s = spots.get(id)!;
          const l = lanes.get(id)!;
          return { left: s.x + l.dx, right: s.x + l.dx + s.w, top: s.y + l.dy, bottom: s.y + l.dy + s.h, z: l.z, cover: l.cover, near: s.near };
        };
        const all = [...inFight].map(at);
        const far = all.filter((c) => !c.near);
        const near = all.filter((c) => c.near);
        // The two sides never overlap.
        for (const f of far) for (const n of near) expect(f.bottom).toBeLessThan(n.top);
        for (const side of [far, near]) {
          side.sort((a, b) => a.left - b.left);
          side.forEach((c, i) => {
            // Inside the table; a packed fight may reach over its edge by part of a card.
            expect(c.left).toBeGreaterThan(-(c.right - c.left) / 2);
            expect(c.right).toBeLessThan(width + (c.right - c.left) / 2);
            const before = side[i - 1];
            if (!before) return expect(c.cover).toBe(0);
            // A creature another one overlaps lies under it, and knows by how much.
            expect(c.cover).toBeCloseTo(Math.max(0, before.right - c.left), 3);
            if (c.cover > EPS) expect(c.z).toBeLessThan(before.z);
          });
        }
      }),
    );
  });

  it("puts a blocker in the middle of what it blocks, and leaves unblocked attackers over their own places", () => {
    fc.assert(
      fc.property(fightArb, ({ width, spots, fight }) => {
        const lanes = combatLanes(spots, fight, width);
        const middle = (ids: number[]) => ids.reduce((sum, id) => sum + spots.get(id)!.x + lanes.get(id)!.dx + spots.get(id)!.w / 2, 0) / ids.length;
        for (const attacker of fight.attackers) {
          const blockers = fight.blocks.filter(([, a]) => a === attacker).map(([b]) => b);
          const only = blockers.every((b) => fight.blocks.filter(([x]) => x === b).length === 1);
          if (blockers.length > 0 && only) expect(middle(blockers)).toBeCloseTo(middle([attacker]), 3);
        }
        if (fight.blocks.length === 0 && spots.get(fight.attackers[0] ?? -1) && (spots.size < 7)) {
          for (const id of fight.attackers) expect(Math.abs(lanes.get(id)!.dx)).toBeLessThan(spots.get(id)!.w);
        }
      }),
    );
  });

  it("keeps creatures that don't fight each other in the order they stood in", () => {
    fc.assert(
      fc.property(fightArb, ({ width, spots, fight }) => {
        const alone = { attackers: fight.attackers, blocks: [] };
        const lanes = combatLanes(spots, alone, width);
        const x = (id: number) => spots.get(id)!.x + lanes.get(id)!.dx;
        for (let i = 1; i < alone.attackers.length; i++) expect(x(alone.attackers[i])).toBeGreaterThan(x(alone.attackers[i - 1]));
      }),
    );
  });
});

describe("clicking lands out of a pile in quick succession", () => {
  it("takes the next land each time, though the row recentres, and never the tapped ones beside it", () => {
    const width = 860;
    const memory: SettleMemory = { x: new Map(), movedAt: new Map() };
    const lands = [1, 2, 3, 4, 5];
    const draw = (tapped: number, now: number) => {
      const piles = [lands.slice(tapped), lands.slice(0, tapped)].filter((p) => p.length > 0);
      const fit = fitRow(piles.map((p) => Math.min(p.length - 1, 3) * 18), width, BACK_TILE);
      stampMoves(memory, piles.map((_, i) => ({ key: i === 0 ? "untapped" : "tapped", x: fit.x[i] })), now);
      return piles;
    };
    const allowed = (key: string, ids: number[], tapped: boolean, now: number) => !movedTooRecently(memory.movedAt.get(key), now) || pressedLast(ids, tapped);

    draw(0, 0);
    let now = 1000;
    for (let tapped = 0; tapped < 4; tapped++) {
      const piles = draw(tapped, now);
      now += 120;
      expect(allowed("untapped", piles[0], false, now)).toBe(true);
      // The pile that just slid in beside it isn't what was aimed at.
      if (tapped > 0) expect(allowed("tapped", piles[1], true, now)).toBe(false);
      rememberPress(piles[0], false);
    }
  });
});
