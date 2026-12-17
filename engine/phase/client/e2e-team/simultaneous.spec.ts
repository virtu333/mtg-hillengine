import { test, expect } from "@playwright/test";
import fc from "fast-check";

import { ProtocolSeat, copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";
import { nextCode } from "./harness/game";

/*
 * Simultaneous decisions (mulligans) over the real server, two protocol seats.
 * A player's answer names the revision it was made against; the server must
 * apply it only to the hand it was made for. Late, repeated and interleaved
 * answers are the input space, so the second test generates schedules.
 */

const deck = { main: copies([60, "Island"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

interface Pair { a: ProtocolSeat; b: ProtocolSeat }

async function openingPair(): Promise<Pair> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  let b: ProtocolSeat | undefined;
  try {
    await a.host(deck, { code });
    b = await ProtocolSeat.connect(server.url, "Ben");
    await b.join(code, deck);
    await a.until("the game", () => a.state !== null);
    const chooser = a.mine() ? a : b;
    await chooser.play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
  } catch (error) {
    a.close();
    b?.close();
    throw error;
  }
  return { a, b };
}

function count(seat: ProtocolSeat, player: number): number | null {
  const wf = seat.state?.waiting_for;
  if (wf?.type !== "MulliganDecision") return null;
  const e = (wf.data as { pending: Array<{ player: number; mulligan_count: number }> }).pending.find((p) => p.player === player);
  return e ? e.mulligan_count : null;
}

const MULLIGAN = { type: "MulliganDecision", data: { choice: { type: "Mulligan" } } };

test("a second Mulligan sent against the old hand's revision is refused", async () => {
  // Outside review 2026-12-15 (#2): a delayed answer for the previous hand
  // could take another mulligan on the new one.
  const { a, b } = await openingPair();
  try {
    const old = a.revision;
    a.act(MULLIGAN, old);
    await a.until("the first mulligan", () => count(a, a.player) === 1);
    a.act(MULLIGAN, old);
    await new Promise((r) => setTimeout(r, 1_000));
    expect(count(a, a.player)).toBe(1);
  } finally {
    a.close();
    b.close();
  }
});

test("an answer made against the current revision always lands, whatever the other seat does", async () => {
  // The guard must not refuse a fresh answer because the other player answered first.
  const { a, b } = await openingPair();
  try {
    const before = a.revision;
    b.act(MULLIGAN);
    await b.until("Ben's mulligan", () => count(b, b.player) === 1);
    // Ana is not shown Ben's mulligan while she decides (only that the game moved on).
    await a.until("Ana's revision moves", () => a.revision > before);
    expect(count(a, b.player)).toBe(0);
    a.act(MULLIGAN);
    await a.until("Ana's mulligan", () => count(a, a.player) === 1, 5_000);
  } finally {
    a.close();
    b.close();
  }
});

test("schedules of late and repeated mulligans never take more mulligans than hands answered", async () => {
  test.slow();
  // Property: each Mulligan is sent against some revision the seat saw; it is
  // meant for the hand that seat held then. However answers interleave and
  // however late they arrive, a player's mulligan count never exceeds the
  // number of distinct hands their Mulligans were meant for.
  const step = fc.record({ who: fc.constantFrom<"a" | "b">("a", "b"), lag: fc.nat({ max: 3 }), wait: fc.boolean() });
  await fc.assert(
    fc.asyncProperty(fc.array(step, { minLength: 2, maxLength: 8 }), async (steps) => {
      const pair = await openingPair();
      const seen: Record<"a" | "b", Array<{ rev: number; hand: number }>> = { a: [], b: [] };
      const meant: Record<"a" | "b", Set<number>> = { a: new Set(), b: new Set() };
      try {
        for (const { who, lag, wait } of steps) {
          const seat = pair[who];
          const mine = count(seat, seat.player);
          if (mine === null) continue; // this seat has kept or the step moved on
          seen[who].push({ rev: seat.revision, hand: mine });
          const pick = seen[who][Math.max(0, seen[who].length - 1 - lag)];
          meant[who].add(pick.hand);
          seat.act(MULLIGAN, pick.rev);
          if (wait) await new Promise((r) => setTimeout(r, 150));
        }
        await new Promise((r) => setTimeout(r, 600));
        for (const who of ["a", "b"] as const) {
          const seat = pair[who];
          // Each seat's own view: the other seat is shown no mulligans while deciding.
          const taken = count(seat, seat.player);
          if (taken === null) continue;
          expect(taken, `${who} took ${taken} mulligans meant for hands ${[...meant[who]]}`).toBeLessThanOrEqual(meant[who].size);
        }
      } finally {
        pair.a.close();
        pair.b.close();
      }
    }),
    { numRuns: 25, seed: Number(process.env.FC_SEED ?? 20261215), endOnFailure: true },
  );
});
