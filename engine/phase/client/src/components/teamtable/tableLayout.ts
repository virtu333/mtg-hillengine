import type { ObjectId } from "../../adapter/types.ts";

/**
 * Where permanents sit on the 900-high table, worked out from the cards alone.
 *
 * Each side has two rows: creatures, planeswalkers and battles in front, lands
 * and everything else behind them. Cards are small whole cards that shrink
 * together as a row fills up. In combat the attackers step into the middle and
 * every blocker stands against what it blocks, so the board itself says who is
 * fighting whom. All of it is arithmetic (nothing is measured on the page), so
 * the row, the combat positions and the click guard always agree.
 */

/** Tops of the far rows and of your land row; your front row stands on NEAR_FRONT_BOTTOM. */
const FAR_BACK_TOP = 44;
const FAR_FRONT_TOP = 139;
const NEAR_FRONT_BOTTOM = 563;
const NEAR_BACK_TOP = 574;
/** The line down the middle of the table. */
export const TABLE_MIDDLE = 351;

export const FRONT_TILE = { min: 92, max: 146 };
export const BACK_TILE = { min: 80, max: 106 };
/** A small card's height for its width. */
const TILE_RATIO = 0.88;
/** How much of an Aura or Equipment shows above the permanent it is on: its name, which is taller on a wide card. */
export function attachPeek(tile: number): number {
  return tile >= 120 ? 26 : 23;
}

const GAP = 10;
const MIN_GAP = 8;
/** Extra room between the lands and the other permanents behind them. */
const GROUP_GAP = 26;
/** At most this much of a card is covered by its neighbour in a crowded row. */
const MAX_COVER = 0.72;

export interface RowFit {
  /** Width and height of every card in the row. */
  tile: number;
  height: number;
  /** Space between neighbours; negative when they overlap. */
  gap: number;
  /** Left edge of each slot, from the row's left edge. */
  x: number[];
}

/**
 * Fits a row into `width`: cards as large as fit between `min` and `max`, then
 * overlapping once they can't get smaller. `fans` is each slot's extra width
 * (a pile's copies). Slots from `breakAt` on stand a little apart.
 */
export function fitRow(fans: readonly number[], width: number, size: { min: number; max: number }, breakAt = 0): RowFit {
  const n = fans.length;
  const split = breakAt > 0 && breakAt < n ? GROUP_GAP : 0;
  const room = width - split;
  const fan = fans.reduce((a, b) => a + b, 0);
  const tile = Math.floor(Math.min(size.max, Math.max(size.min, (room - fan - MIN_GAP * (n - 1)) / Math.max(1, n))));
  const cards = tile * n + fan;
  const gap = n < 2 ? GAP : Math.max(Math.min(GAP, (room - cards) / (n - 1)), -tile * MAX_COVER);
  let x = (width - (cards + gap * Math.max(0, n - 1) + split)) / 2;
  const xs = fans.map((f, i) => {
    if (split && i === breakAt) x += split;
    const at = x;
    x += tile + f + gap;
    return at;
  });
  return { tile, height: Math.round(tile * TILE_RATIO), gap, x: xs };
}

/** The top of a row of cards `height` tall. */
export function rowTop(near: boolean, front: boolean, height: number): number {
  if (near) return front ? NEAR_FRONT_BOTTOM - height : NEAR_BACK_TOP;
  return front ? FAR_FRONT_TOP : FAR_BACK_TOP;
}

/** A card's place in its row. Both sides share the same left edge. */
export interface Spot {
  x: number;
  y: number;
  w: number;
  h: number;
  /** Height of what shows above it (its Auras and Equipment). */
  peek: number;
  near: boolean;
}

/** How far a card in combat stands from its place in the row, and how high it is drawn. */
export interface Lane {
  dx: number;
  dy: number;
  z: number;
  /** How much of its left side the creature beside it covers. */
  cover: number;
}

export interface Fight {
  attackers: readonly ObjectId[];
  /** Who blocks whom: [blocker, attacker]. */
  blocks: readonly (readonly [ObjectId, ObjectId])[];
}

export const NO_FIGHT: Fight = { attackers: [], blocks: [] };

/** Attackers and blockers stand this far from the line they meet on. */
const LINE_GAP = 3;
/** Space between two fights, and between creatures ganging up. */
const FIGHT_GAP = 6;
/** The leftmost card in combat; the ones to its right go under it. Under the hover preview (30), the hovered card (33) and the motion layer (28). */
const LANE_Z_CAP = 27;

/**
 * Positions `centers` as close as possible to where they are wanted, in order,
 * with at least `need[i]` between neighbours i and i+1 (the pooled-averages
 * solution), and inside [lo, hi].
 */
function spread(centers: readonly number[], need: readonly number[], lo: number, hi: number): number[] {
  const offset: number[] = [0];
  for (let i = 1; i < centers.length; i++) offset.push(offset[i - 1] + need[i - 1]);
  const pools: { sum: number; n: number }[] = [];
  centers.forEach((c, i) => {
    pools.push({ sum: c - offset[i], n: 1 });
    while (pools.length > 1) {
      const b = pools[pools.length - 1];
      const a = pools[pools.length - 2];
      if (a.sum / a.n <= b.sum / b.n) break;
      pools.splice(-2, 2, { sum: a.sum + b.sum, n: a.n + b.n });
    }
  });
  const max = hi - (offset[offset.length - 1] ?? 0);
  return pools
    .flatMap((p) => Array<number>(p.n).fill(p.sum / p.n))
    .map((e, i) => Math.max(lo, Math.min(e, max)) + offset[i]);
}

/**
 * Where everything in combat stands. Creatures that fight each other form one
 * group: attackers on one side of the line, their blockers side by side on the
 * other, both centred. A group stays over its attackers' places in the row
 * unless it would run into the next one; then the groups shift apart, and when
 * they can't all fit in `width` they overlap evenly.
 */
export function combatLanes(spots: ReadonlyMap<ObjectId, Spot>, fight: Fight, width: number): Map<ObjectId, Lane> {
  const lanes = new Map<ObjectId, Lane>();
  const attackers = [...new Set(fight.attackers)].filter((id) => spots.has(id));
  if (attackers.length === 0) return lanes;
  const center = (id: ObjectId) => spots.get(id)!.x + spots.get(id)!.w / 2;
  attackers.sort((a, b) => center(a) - center(b));
  const blocks = fight.blocks.filter(([b, a]) => spots.has(b) && attackers.includes(a));

  // Groups: attackers joined by a blocker they share (a creature blocking two).
  const group = new Map<ObjectId, ObjectId>(attackers.map((id) => [id, id]));
  const root = (id: ObjectId): ObjectId => (group.get(id) === id ? id : root(group.get(id)!));
  const blockedBy = new Map<ObjectId, ObjectId[]>();
  for (const [blocker, attacker] of blocks) {
    const first = blockedBy.get(blocker)?.[0];
    if (first != null) group.set(root(attacker), root(first));
    blockedBy.set(blocker, [...(blockedBy.get(blocker) ?? []), attacker]);
  }
  const mean = (ids: readonly ObjectId[], at: (id: ObjectId) => number) => ids.reduce((sum, id) => sum + at(id), 0) / ids.length;
  const groups = [...new Set(attackers.map(root))].map((g) => {
    const front = attackers.filter((id) => root(id) === g);
    const back = [...blockedBy.keys()]
      .filter((b) => root(blockedBy.get(b)![0]) === g)
      .sort((a, b) => mean(blockedBy.get(a)!, (id) => front.indexOf(id)) - mean(blockedBy.get(b)!, (id) => front.indexOf(id)) || center(a) - center(b));
    const span = (ids: readonly ObjectId[]) => ids.reduce((sum, id) => sum + spots.get(id)!.w, 0) + FIGHT_GAP * Math.max(0, ids.length - 1);
    return { front, back, at: mean(front, center), w: Math.max(span(front), span(back)) };
  }).sort((a, b) => a.at - b.at);

  const first = groups[0];
  const last = groups[groups.length - 1];
  const need = groups.slice(1).map((g, i) => (groups[i].w + g.w) / 2 + FIGHT_GAP);
  const total = first.w / 2 + need.reduce((a, b) => a + b, 0) + last.w / 2;
  // Too much for the table's width: everything closes up by the same share.
  const k = Math.min(1, width / total);
  const centers = spread(groups.map((g) => g.at), need.map((n) => n * k), (first.w * k) / 2, width - (last.w * k) / 2);

  const nearAttacks = spots.get(attackers[0])!.near;
  // The two sides meet in the middle, or as far past it as it takes for the
  // blockers not to cover the names in their own row.
  const guard = Math.max(0, ...[...spots.values()].filter((s) => s.near !== nearAttacks).map((s) => s.h));
  const line = nearAttacks
    ? Math.max(TABLE_MIDDLE, FAR_FRONT_TOP + 2 * guard + 8)
    : Math.min(TABLE_MIDDLE, NEAR_FRONT_BOTTOM - 2 * guard - 8);

  /** Right edge of the last creature placed on each side. */
  const edge = { near: -Infinity, far: -Infinity };
  const placed = { near: 0, far: 0 };
  const place = (ids: readonly ObjectId[], middle: number) => {
    const step = (id: ObjectId) => (spots.get(id)!.w + FIGHT_GAP) * k;
    let x = middle - ids.reduce((sum, id) => sum + step(id), 0) / 2;
    for (const id of ids) {
      const spot = spots.get(id)!;
      const side = spot.near ? "near" : "far";
      const left = x + step(id) / 2 - spot.w / 2;
      x += step(id);
      const y = spot.near ? line + LINE_GAP + spot.peek : line - LINE_GAP - spot.h;
      lanes.set(id, {
        dx: left - spot.x,
        dy: y - spot.y,
        // Left over right, as in a crowded row: each card's P/T stays in view.
        z: Math.max(1, LANE_Z_CAP - placed[side]),
        cover: Math.max(0, edge[side] - left),
      });
      edge[side] = left + spot.w;
      placed[side] += 1;
    }
  };
  groups.forEach((g, i) => {
    place(g.front, centers[i]);
    place(g.back, centers[i]);
  });
  return lanes;
}
