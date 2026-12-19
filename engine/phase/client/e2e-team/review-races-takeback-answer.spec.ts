import { test, expect } from "@playwright/test";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (races, RC-05). A takeback answer used to name no
 * request: `RespondTakeback { approve }` was applied to whatever request was
 * pending when it arrived. Now each request has a number and the answer names it. An "Approve" clicked for Ana's first request (take back her land)
 * that reaches the server after she withdrew it, played on and asked again
 * approves the second request, which takes back something else.
 *
 * Protocol only (two raw sockets): run with E2E_NO_WEB=1.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const KEEP = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };

/** How many of `type` the seat has received. */
const count = (seat: ProtocolSeat, type: string) => seat.seen.filter((t) => t === type).length;

test("an Approve made for one takeback request does not approve the next one", async () => {
  const code = nextCode();
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  const ben = await ProtocolSeat.connect(server.url, "Ben");
  try {
    await ana.host(deck, { code, sandbox: true });
    await ben.join(code, deck);
    await ana.until("the game", () => ana.state !== null);
    await (ana.mine() ? ana : ben).play({ type: "ChooseStartingPlayer", data: { player: ana.player } });
    for (const seat of [ana, ben]) {
      await seat.until("the mulligan step", () => seat.state?.waiting_for.type === "MulliganDecision");
      await ana.until("both seats caught up", () => ana.revision === ben.revision, 3_000).catch(() => {});
      await seat.play(KEEP);
    }
    await ana.until("Ana's first main phase", () => ana.mine() && ana.state?.waiting_for.type === "Priority");
    await ana.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: ana.player } });
    await ana.until("Ana's main phase", () => ana.state?.phase === "PreCombatMain" && ana.mine());
    await ana.debug({ type: "CreateCard", data: { card_name: "Llanowar Elves", owner: ana.player, zone: "Hand", count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
    const elves = ana.objectsNamed("Llanowar Elves", "Hand")[0].id;

    // 1. Ana plays a land and asks to take it back. Ben sees request 1.
    const land = ana.legal.find((a) => a.type === "PlayLand");
    if (!land) throw new Error(`Ana has no land to play: ${JSON.stringify(ana.state?.waiting_for)} phase=${ana.state?.phase} active=${ana.state?.active_player} me=${ana.player} legal=${JSON.stringify(ana.legal).slice(0, 600)}`);
    await ana.play(land);
    ana.send({ type: "RequestTakeback" });
    await ben.until("request 1", () => count(ben, "TakebackRequested") === 1);
    const firstRequest = ben["queue" as keyof ProtocolSeat] as unknown as Array<{ type: string; data?: Record<string, unknown> }>;
    const request1 = firstRequest.filter((m) => m.type === "TakebackRequested")[0]?.data ?? {};

    // 2. Before Ben's answer is in, Ana withdraws it, casts her Elves and asks again.
    ana.send({ type: "CancelTakeback" });
    await ana.until("request 1 withdrawn", () => count(ana, "TakebackResolved") === 1);
    const cast = ana.legal.find((a) => a.type === "CastSpell" && (a.data as { object_id: number }).object_id === elves);
    if (!cast) throw new Error(`no cast of Llanowar Elves offered: ${JSON.stringify(ana.legal).slice(0, 300)}`);
    await ana.play(cast);
    await ana.until("Elves on the stack", () => ana.state!.stack.length === 1);
    ana.send({ type: "RequestTakeback" });
    await ben.until("request 2", () => count(ben, "TakebackRequested") === 2);

    // 3. Ben's Approve for request 1 arrives now. It echoes everything the
    // server told him about request 1: its number, which the table sends back.
    expect(request1.request, "request 1 carries its number").toEqual(expect.any(Number));
    ben.send({ type: "RespondTakeback", data: { approve: true, request: request1.request } });
    await ana.until("an answer", () => count(ana, "TakebackResolved") >= 2 || ben.rejected.length > 0, 3_000).catch(() => {});
    await new Promise((r) => setTimeout(r, 500));

    // Request 2 (take back the Elves) was never approved by anyone: the Elves stay cast.
    expect(ana.objectsNamed("Llanowar Elves").map((o) => o.zone), "the Elves went back to Ana's hand").toEqual(["Stack"]);
    expect(ana.state!.stack, "Ben's answer to request 1 approved request 2: the Elves cast was taken back").toHaveLength(1);
  } finally {
    ana.close();
    ben.close();
  }
});
