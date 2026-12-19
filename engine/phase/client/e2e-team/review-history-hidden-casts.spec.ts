import { test, expect } from "@playwright/test";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Adversarial review 2026-12-18, area "hidden-after" (HA-04).
 *
 * Live, a spell the other seat is still casting is hidden until it is paid for, and a cast they
 * back out of is never shown (cast hold, hidden-cast.spec.ts). A blind Review prompt must show the
 * acting seat only what that seat saw. This spec records a real game on the real server, in which
 * Ben starts Shock at Ana's Grizzly Bears, gets as far as paying, and cancels. Ana then makes a
 * decision. The recorded log goes to the server's own /review endpoints, as the workspace sends it.
 * Ana's own replay view hides the cast (it runs the cast hold), and so does the blind Review
 * prompt's history, which used to keep the cast's "Grizzly Bears is targeted by a card" line.
 *
 * Protocol-only: run with E2E_NO_WEB=1.
 */

const TOKEN = "review-e2e-token";
const deck = { main: copies([60, "Mountain"]) };
const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };

let server: RunningServer;
let decisions: string;
let http: string;

test.beforeAll(async () => {
  decisions = mkdtempSync(join(tmpdir(), "phase-e2e-decisions-"));
  // PHASE_DECISIONS_DIR records the game; PHASE_WORKSPACE_TOKEN mounts /review (and nothing else here:
  // no PHASE_WORKSPACE_URL, so nothing is sent anywhere).
  server = await startServer({ PHASE_DECISIONS_DIR: decisions, PHASE_WORKSPACE_TOKEN: TOKEN });
  http = server.url.replace(/^ws:/, "http:").replace(/\/ws$/, "");
});
test.afterAll(async () => {
  await server?.stop();
  if (decisions) rmSync(decisions, { recursive: true, force: true });
});

async function debugCreate(host: ProtocolSeat, name: string, owner: number, zone: string): Promise<void> {
  await host.debug({ type: "CreateCard", data: { card_name: name, owner, zone, count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
}

/** A parsed /review answer: the tests read a few fields of it. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Answer = any;

async function review(path: string, log: Buffer, token: string | null = TOKEN): Promise<{ status: number; json: Answer }> {
  const res = await fetch(`${http}${path}`, {
    method: "POST",
    headers: { "content-type": "application/gzip", ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: new Uint8Array(log),
  });
  const text = await res.text();
  let json: unknown;
  try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
}

interface Recorded { log: Buffer; text: string; ana: number; ben: number; bears: number }

/** Plays the game described above and returns its closed decision log. */
async function recordGame(): Promise<Recorded> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben").catch((error: unknown) => { a.close(); throw error; });
  try {
    await a.host(deck, { code, sandbox: true });
    await b.join(code, deck);
    await a.until("the game", () => a.state !== null);
    await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) {
      await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
      await a.until("both seats caught up", () => a.revision === b.revision, 3_000).catch(() => {});
      await s.play(KEEP);
    }
    await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");

    // Ben's main phase: a Mountain, Shock in hand. Ana has Grizzly Bears.
    await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: b.player } });
    await debugCreate(a, "Mountain", b.player, "Battlefield");
    await debugCreate(a, "Grizzly Bears", a.player, "Battlefield");
    await debugCreate(a, "Shock", b.player, "Hand");
    await b.until("Ben's priority with Shock in hand", () => b.mine() && b.objectsNamed("Shock", "Hand").length === 1);
    const shock = b.objectsNamed("Shock", "Hand")[0].id;
    const bears = a.objectsNamed("Grizzly Bears", "Battlefield")[0].id;

    // Ben casts Shock paying by hand (what the team table sends), aims it at the Bears, then cancels at Pay.
    const cast = b.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === shock);
    if (!cast) throw new Error(`no cast of Shock offered: ${JSON.stringify(b.legal).slice(0, 300)}`);
    await b.play({ type: "CastSpell", data: { ...(cast.data as object), payment_mode: { type: "Manual" } } });
    await b.until("Shock's target", () => b.state?.waiting_for.type === "TargetSelection");
    const target = b.legal.find((x) => x.type === "ChooseTarget" && JSON.stringify(x.data).includes(`${bears}`));
    if (!target) throw new Error(`no target on the Bears offered: ${JSON.stringify(b.legal).slice(0, 300)}`);
    await b.play(target);
    await b.until("the Pay step", () => b.state?.waiting_for.type === "ManaPayment");
    // Live, Ana has been shown none of it.
    expect(a.state!.stack.length, "Ana's live view shows no spell while Ben pays").toBe(0);
    expect(JSON.stringify(a.state!.objects)).not.toContain("Shock");
    await b.play({ type: "CancelCast" });
    await b.until("Ben's priority again", () => b.state?.waiting_for.type === "Priority" && b.mine());

    // Ana's turn: she passes priority once. That pass is the decision put to reviewers.
    // Her seat first hears that the game moved (the cancel reaches it as a new revision): an
    // action sent against the older one is refused as stale.
    await a.until("Ana's seat to catch up", () => a.revision === b.revision);
    await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: a.player } });
    await a.until("Ana's priority", () => a.mine() && a.state?.waiting_for.type === "Priority");
    await a.play({ type: "PassPriority" });

    // The match ends, which closes the log.
    a.send({ type: "Concede" });
    await a.until("the result", () => a.gameOver !== null || a.state?.waiting_for.type === "GameOver", 20_000);
    let file: string | undefined;
    for (let i = 0; i < 80 && !file; i++) {
      file = readdirSync(decisions).find((n) => n.startsWith(`${code}-`) && n.endsWith(".jsonl.gz"));
      if (!file) await new Promise((r) => setTimeout(r, 250));
    }
    if (!file) throw new Error(`no closed decision log for ${code} in ${decisions}: ${readdirSync(decisions).join(", ")}`);
    const log = readFileSync(join(decisions, file));
    return { log, text: gunzipSync(log).toString("utf8"), ana: a.player, ben: b.player, bears };
  } finally {
    a.close();
    b.close();
  }
}

test.describe("what a recorded game shows one seat afterwards", () => {
  let game: Recorded;
  test.beforeAll(async () => { game = await recordGame(); });

  test("the /review endpoints need the workspace token", async () => {
    expect((await review("/review/index", game.log, null)).status).toBe(401);
    expect((await review("/review/index", game.log, "wrong")).status).toBe(401);
    expect((await review("/review/replay?seat=0&hands=both", game.log, null)).status).toBe(401);
    expect((await review("/review/index", game.log)).status).toBe(200);
  });

  test("the log itself holds the cancelled cast (so the test can tell hidden from absent)", async () => {
    expect(game.text).toContain("CancelCast");
    expect(game.text).toContain("Shock");
  });

  test("Ana's own replay view never shows the Shock Ben backed out of", async () => {
    const seat = await review(`/review/replay?seat=${game.ana}&hands=seat`, game.log);
    expect(seat.status).toBe(200);
    expect(seat.json.steps.length).toBeGreaterThan(0);
    // Neither a step's label nor any board patch names the card.
    expect(JSON.stringify(seat.json.steps)).not.toContain("Shock");
    expect(JSON.stringify(seat.json.frames)).not.toContain("Shock");
    if (process.env.HA_DUMP) console.log("SEAT STEPS", JSON.stringify(seat.json.steps.map((x: { ordinal?: number; actor?: number; label: string }) => `${x.ordinal ?? "-"}:${x.actor ?? "-"}:${x.label}`)));
    // The both-hands view does show it: the check above is not vacuous.
    const both = await review(`/review/replay?seat=${game.ana}&hands=both`, game.log);
    expect(JSON.stringify(both.json)).toContain("Shock");
  });

  test("a blind Review prompt for Ana's decision does not tell reviewers about the Shock Ben backed out of", async () => {
    const index = await review("/review/index", game.log);
    expect(index.status).toBe(200);
    const decisionsList = index.json.decisions as Array<{ ordinal: number; line: number; actor: number; prompt?: string; label: string; verified: boolean }>;
    const cancel = decisionsList.find((d) => d.actor === game.ben && /cancel/i.test(d.label));
    expect(cancel, `no cancel in the index: ${JSON.stringify(decisionsList.map((d) => `${d.actor}:${d.label}`))}`).toBeTruthy();
    const pass = decisionsList.find((d) => d.actor === game.ana && d.ordinal > cancel!.ordinal && d.prompt === "Priority" && d.verified);
    expect(pass, `no pass by Ana after the cancel: ${JSON.stringify(decisionsList.map((d) => `${d.ordinal}:${d.actor}:${d.prompt}:${d.label}:${d.verified}`))}`).toBeTruthy();

    const position = await review(`/review/position?ordinal=${pass!.ordinal}&line=${pass!.line}`, game.log);
    expect(position.status, JSON.stringify(position.json)).toBe(200);
    expect(position.json.seat).toBe(game.ana);
    const prompt = JSON.stringify(position.json.prompt);
    if (process.env.HA_DUMP) console.log("INDEX", JSON.stringify(decisionsList.map((d) => `${d.ordinal}:${d.actor}:${d.prompt}:${d.label}:${d.verified}`)), "\nHISTORY", JSON.stringify(position.json.prompt.history), "\nREVEAL", JSON.stringify(position.json.reveal), "\nBOARD", JSON.stringify(position.json.prompt.board));
    // Ana never saw the cast: nothing a reviewer is shown before answering may name it...
    expect(prompt, `prompt history: ${JSON.stringify(position.json.prompt.history)}`).not.toContain("Shock");
    // ...or say that it happened. Live she was sent no line at all for it (hidden-cast.spec.ts), so
    // "Grizzly Bears is targeted by a card" tells reviewers Ben holds something he aimed at the Bears.
    const history = (position.json.prompt.history as Array<{ text: string }>).map((l) => l.text);
    expect(history.filter((line) => /targeted/i.test(line)), `prompt history: ${JSON.stringify(history)}`).toEqual([]);
  });
});
