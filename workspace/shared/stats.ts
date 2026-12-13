/** Small, hand-checkable statistics for match results. */

/** Wilson score interval for a binomial proportion. z = 1.96 gives 95%. */
export function wilson(wins: number, n: number, z = 1.96): { lo: number; hi: number; p: number } {
  if (n <= 0) return { lo: 0, hi: 1, p: NaN };
  const p = wins / n;
  const z2 = z * z;
  const denom = 1 + z2 / n;
  const center = (p + z2 / (2 * n)) / denom;
  const half = (z * Math.sqrt((p * (1 - p)) / n + z2 / (4 * n * n))) / denom;
  return { lo: Math.max(0, center - half), hi: Math.min(1, center + half), p };
}

/** Matches needed for a 95% interval of +/- `halfWidth` at a 50% win rate. */
export function matchesForHalfWidth(halfWidth: number): number {
  return Math.ceil((0.98 / halfWidth) ** 2);
}

export interface Record3 { w: number; l: number; d: number }
export const emptyRecord = (): Record3 => ({ w: 0, l: 0, d: 0 });
export const played = (r: Record3) => r.w + r.l + r.d;
/** Win rate counting draws as half, which keeps the Wilson interval meaningful. */
export const winRate = (r: Record3) => (played(r) ? (r.w + r.d / 2) / played(r) : NaN);
/** Match points per round: 3 per win, 1 per draw. */
export const matchPoints = (r: Record3) => (played(r) ? (3 * r.w + r.d) / played(r) : NaN);
