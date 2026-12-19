import { test, expect } from "@playwright/test";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Adversarial review 2026-12-18, area "hidden-after" (HA-06).
 *
 * Blind Review reveals a decision in two steps: "what was played" right after the reviewer
 * answers, and "what happened next" (and the result) only when they ask for the rest. On the team
 * table a spell is paid for by hand: Cast, then Pay, and Pay reaches the server as PassPriority.
 * The reviewed decision is the Cast; the engine's "casts Shock" line comes with the Pay.
 * This spec records such a cast on the real server and asks its /review/position for it.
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
  server = await startServer({ PHASE_DECISIONS_DIR: decisions, PHASE_WORKSPACE_TOKEN: TOKEN });
  http = server.url.replace(/^ws:/, "http:").replace(/\/ws$/, "");
});
test.afterAll(async () => {
  await server?.stop();
  if (decisions) rmSync(decisions, { recursive: true, force: true });
});

/** A parsed /review answer: the test reads a few fields of it. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Answer = any;

async function review(path: string, log: Buffer): Promise<{ status: number; json: Answer }> {
  const res = await fetch(`${http}${path}`, { method: "POST", headers: { "content-type": "application/gzip", authorization: `Bearer ${TOKEN}` }, body: new Uint8Array(log) });
  const text = await res.text();
  let json: unknown;
  try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json };
}

test("the play shown after answering names the spell that was cast and paid for by hand", async () => {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben").catch((error: unknown) => { a.close(); throw error; });
  let log: Buffer;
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
    await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: b.player } });
    for (const [card_name, zone] of [["Mountain", "Battlefield"], ["Shock", "Hand"]] as const) {
      await a.debug({ type: "CreateCard", data: { card_name, owner: b.player, zone, count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
    }
    await b.until("Ben's priority with Shock in hand", () => b.mine() && b.objectsNamed("Shock", "Hand").length === 1);
    const shock = b.objectsNamed("Shock", "Hand")[0].id;

    // Cast, aim at Ana, Pay: the three things the table sends for one hand-paid spell.
    const cast = b.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === shock);
    if (!cast) throw new Error(`no cast of Shock offered: ${JSON.stringify(b.legal).slice(0, 300)}`);
    await b.play({ type: "CastSpell", data: { ...(cast.data as object), payment_mode: { type: "Manual" } } });
    await b.until("Shock's target", () => b.state?.waiting_for.type === "TargetSelection");
    const target = b.legal.find((x) => x.type === "ChooseTarget" && JSON.stringify(x.data).includes(`"Player":${a.player}`));
    if (!target) throw new Error(`no target on Ana offered: ${JSON.stringify(b.legal).slice(0, 400)}`);
    await b.play(target);
    await b.until("the Pay step", () => b.state?.waiting_for.type === "ManaPayment");
    await b.play({ type: "PassPriority" });
    await b.until("Shock on the stack", () => (b.state?.stack.length ?? 0) === 1 && b.state?.waiting_for.type === "Priority");

    a.send({ type: "Concede" });
    await a.until("the result", () => a.gameOver !== null || a.state?.waiting_for.type === "GameOver", 20_000);
    let file: string | undefined;
    for (let i = 0; i < 80 && !file; i++) {
      file = readdirSync(decisions).find((n) => n.startsWith(`${code}-`) && n.endsWith(".jsonl.gz"));
      if (!file) await new Promise((r) => setTimeout(r, 250));
    }
    if (!file) throw new Error(`no closed decision log for ${code}: ${readdirSync(decisions).join(", ")}`);
    log = readFileSync(join(decisions, file));
  } finally {
    a.close();
    b.close();
  }

  const index = await review("/review/index", log);
  expect(index.status).toBe(200);
  const list = index.json.decisions as Array<{ ordinal: number; line: number; actor: number; prompt?: string; label: string }>;
  const castAt = list.find((d) => d.actor === b.player && d.prompt === "Priority" && /cast spell/i.test(d.label));
  expect(castAt, JSON.stringify(list.map((d) => `${d.ordinal}:${d.actor}:${d.prompt}:${d.label}`))).toBeTruthy();
  const position = await review(`/review/position?ordinal=${castAt!.ordinal}&line=${castAt!.line}`, log);
  expect(position.status, JSON.stringify(position.json)).toBe(200);
  const played = (position.json.reveal.played as Array<{ text: string }>).map((l) => l.text);
  const next = (position.json.reveal.continuation as Array<{ text: string }>).map((l) => l.text);
  // The reviewer has answered "what would you do": the play they are shown is the cast, by name.
  expect(played.some((line) => /cast Shock/i.test(line)), `played: ${JSON.stringify(played)}; what happened next: ${JSON.stringify(next)}`).toBe(true);
  // And it is not repeated as something that happened afterwards.
  expect(next.filter((line) => /cast Shock/i.test(line)), `what happened next: ${JSON.stringify(next)}`).toEqual([]);
});
