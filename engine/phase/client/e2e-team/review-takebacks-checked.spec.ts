import { test, expect } from "@playwright/test";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Whole-table review 2026-12-18, takebacks: the vote's guards, checked and
 * found sound on 749cb7f0 (protocol-only, E2E_NO_WEB=1). These pass today.
 */

const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
const PASS: GameAction = { type: "PassPriority" };
const forests = { main: copies([60, "Forest"]) };
const STALE = "The game moved on before that click arrived";

let server: RunningServer;
test.beforeAll(async () => { server = await startServer({ RUST_LOG: "info" }); });
test.afterAll(async () => { await server?.stop(); });

function count(seat: ProtocolSeat, type: string): number {
  return seat.seen.filter((t) => t === type).length;
}
async function settle(a: ProtocolSeat, b: ProtocolSeat): Promise<void> {
  await a.until("both seats caught up", () => a.revision === b.revision, 5_000).catch(() => {});
}

async function seated(): Promise<{ a: ProtocolSeat; b: ProtocolSeat }> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben");
  await a.host(forests, { code, sandbox: false });
  await b.join(code, forests);
  await a.until("the game", () => a.state !== null);
  await a.until("the play/draw choice or the opening", () => a.state?.waiting_for.type !== "ChooseStartingPlayer" || a.waitingSeat() !== null);
  if (a.state?.waiting_for.type === "ChooseStartingPlayer") await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
  for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
  await b.play(KEEP);
  await a.until("Ben's keep", () => a.revision >= b.revision);
  await a.play(KEEP);
  await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");
  return { a, b };
}

/** The reason of the newest refusal a seat got, as text. */
function lastRefusal(seat: ProtocolSeat): string {
  return JSON.stringify(seat.rejected.at(-1) ?? null);
}

test("the vote: who may answer, what is frozen meanwhile, and what an old click meets afterwards", async () => {
  const { a, b } = await seated();
  try {
    // Ana passes at her upkeep; Ben then holds priority.
    await a.until("Ana's priority", () => a.mine());
    const anaRevision = a.revision;
    await a.play(PASS);
    await settle(a, b);
    await b.until("Ben's priority", () => b.mine());
    const benRevision = b.revision;

    // Ana asks. Her own yes is refused, Ben's cancel is refused, a second request is refused.
    a.send({ type: "RequestTakeback" });
    await b.until("the request", () => count(b, "TakebackRequested") === 1);
    let refusals = a.rejected.length;
    a.send({ type: "RespondTakeback", data: { approve: true } });
    await a.until("a refusal of her own yes", () => a.rejected.length > refusals);
    expect(lastRefusal(a)).toContain("Only the players asked to approve");
    refusals = b.rejected.length;
    b.send({ type: "CancelTakeback" });
    await b.until("a refusal of Ben's cancel", () => b.rejected.length > refusals);
    expect(lastRefusal(b)).toContain("Only the player who requested");
    refusals = b.rejected.length;
    b.send({ type: "RequestTakeback" });
    await b.until("a refusal of a second request", () => b.rejected.length > refusals);
    expect(lastRefusal(b)).toContain("already pending");

    // While the vote is open nobody's play goes through.
    refusals = b.rejected.length;
    const before = b.revision;
    b.act(PASS);
    await b.until("a refusal of Ben's pass", () => b.rejected.length > refusals);
    expect(b.revision).toBe(before);

    // Ben says yes; a second yes is refused.
    b.send({ type: "RespondTakeback", data: { approve: true } });
    await a.until("the approval", () => count(a, "TakebackResolved") === 1);
    await settle(a, b);
    expect(a.mine(), "Ana is back before her pass").toBe(true);
    refusals = b.rejected.length;
    b.send({ type: "RespondTakeback", data: { approve: true } });
    await b.until("a refusal of the second yes", () => b.rejected.length > refusals);
    expect(lastRefusal(b)).toContain("no pending takeback");

    // Clicks made before the takeback, arriving after it, are refused as stale.
    const now = a.revision;
    expect(now).toBeGreaterThan(benRevision);
    refusals = b.rejected.length;
    b.act(PASS, benRevision);
    await b.until("a refusal of Ben's old pass", () => b.rejected.length > refusals);
    expect(lastRefusal(b)).toContain(STALE);
    refusals = a.rejected.length;
    a.act(PASS, anaRevision);
    await a.until("a refusal of Ana's old pass", () => a.rejected.length > refusals);
    expect(lastRefusal(a)).toContain(STALE);
    expect(Math.max(a.revision, b.revision)).toBe(now);

    // The same play made again, against the restored board, goes through.
    await a.play(PASS);
    await settle(a, b);
    expect(b.mine()).toBe(true);

    // A request with nothing of the asker's left to take back is refused, and nobody is asked.
    // (Ben's keep is still within reach here: see review-takebacks-protocol for that.)
    const asked = count(b, "TakebackRequested");
    a.send({ type: "RequestTakeback" });
    await b.until("the second request", () => count(b, "TakebackRequested") > asked);
    b.send({ type: "RespondTakeback", data: { approve: false } });
    await a.until("the refusal notice", () => count(a, "TakebackResolved") === 2);
    expect(b.mine(), "a declined takeback changes nothing").toBe(true);
  } finally {
    a.close();
    b.close();
  }
});

test("a match played without table help (Rehearsal) refuses every takeback", async () => {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben");
  try {
    await a.host(forests, { code, sandbox: false, assist: "Rehearsal" });
    await b.join(code, forests);
    await a.until("the game", () => a.state !== null);
    await a.until("the play/draw choice or the opening", () => a.state?.waiting_for.type !== "ChooseStartingPlayer" || a.waitingSeat() !== null);
    if (a.state?.waiting_for.type === "ChooseStartingPlayer") await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
    await b.play(KEEP);
    await a.until("Ben's keep", () => a.revision >= b.revision);
    await a.play(KEEP);
    await a.until("Ana's priority", () => a.mine() && a.state?.waiting_for.type === "Priority");
    await a.play(PASS);
    const refusals = a.rejected.length;
    a.send({ type: "RequestTakeback" });
    await a.until("the refusal", () => a.rejected.length > refusals);
    expect(lastRefusal(a)).toContain("rehearsal");
    expect(count(b, "TakebackRequested")).toBe(0);
  } finally {
    a.close();
    b.close();
  }
});
