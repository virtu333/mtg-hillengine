import { test, expect } from "@playwright/test";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Adversarial review 2026-12-18, area "saved data": what the server writes to a match's decision
 * log (PHASE_DECISIONS_DIR), read line by line after a short game. Two protocol seats, no browser.
 */

type Line = Record<string, unknown> & { t: string };
const deck = { main: copies([60, "Forest"]) };
const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
/** Where a run's log is copied for the review's evidence folder, when set. */
const KEEP_LOGS = process.env.SD_KEEP_LOGS;

interface Pair { a: ProtocolSeat; b: ProtocolSeat; code: string }

async function game(server: RunningServer, opts: { sandbox?: boolean } = {}): Promise<Pair> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  let b: ProtocolSeat | undefined;
  try {
    await a.host(deck, { code, sandbox: opts.sandbox });
    b = await ProtocolSeat.connect(server.url, "Ben");
    await b.join(code, deck);
    await a.until("the game", () => a.state !== null);
    const chooser = a.mine() ? a : b;
    await chooser.play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
    await a.play(KEEP);
    await b.until("Ana's keep", () => b!.revision >= a.revision);
    await b.play(KEEP);
    await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");
  } catch (error) {
    a.close();
    b?.close();
    throw error;
  }
  return { a, b, code };
}

/** The finished match's decision log, once the server has closed it. */
async function closedLog(dir: string, code: string, label: string): Promise<Line[]> {
  const deadline = Date.now() + 20_000;
  for (;;) {
    const name = readdirSync(dir).find((n) => n.startsWith(`${code}-`) && (n.endsWith(".jsonl.gz") || n.endsWith(".jsonl")) && !n.includes("unfinished"));
    if (name) {
      // The raw file is gzipped off the game's thread right after it is closed; read whichever is whole.
      try {
        const raw = readFileSync(join(dir, name));
        const text = name.endsWith(".gz") ? gunzipSync(raw).toString("utf8") : raw.toString("utf8");
        const lines = text.split("\n").filter((l) => l.trim()).map((l) => JSON.parse(l) as Line);
        if (lines.at(-1)?.t === "end") {
          if (KEEP_LOGS) writeFileSync(join(KEEP_LOGS, `${label}.jsonl`), lines.map((l) => (l.t === "snap" ? JSON.stringify({ t: "snap", ts: l.ts, rev: l.rev, state: "(left out)" }) : JSON.stringify(l))).join("\n") + "\n");
          return lines;
        }
      } catch {
        // Mid-rename or mid-write: look again.
      }
    }
    if (Date.now() > deadline) throw new Error(`no closed decision log for ${code} in ${dir}: ${readdirSync(dir).join(", ")}`);
    await new Promise((r) => setTimeout(r, 200));
  }
}

/** Both seats pass at each window until Ana may play a land (her first main phase). */
async function toLandDrop(a: ProtocolSeat, b: ProtocolSeat): Promise<void> {
  const deadline = Date.now() + 30_000;
  const ready = () => a.mine() && a.legal.some((x) => x.type === "PlayLand");
  while (!ready()) {
    if (Date.now() > deadline) throw new Error(`no land drop for Ana: ${JSON.stringify(a.state?.waiting_for)} phase ${a.state?.phase} turn ${a.state?.turn_number}`);
    for (const s of [a, b]) {
      if (ready()) break;
      if (s.mine() && s.state?.waiting_for.type === "Priority") await s.play({ type: "PassPriority" }).catch(() => undefined);
    }
    await a.until("both seats caught up", () => a.revision === b.revision, 3_000).catch(() => {});
    await new Promise((r) => setTimeout(r, 30));
  }
}

async function takeback(asker: ProtocolSeat, other: ProtocolSeat): Promise<void> {
  const resolved = asker.seen.filter((t) => t === "TakebackResolved").length;
  const asked = other.seen.filter((t) => t === "TakebackRequested").length;
  const refused = asker.rejected.length;
  asker.send({ type: "RequestTakeback" });
  await other.until("the takeback request", () => other.seen.filter((t) => t === "TakebackRequested").length > asked || asker.rejected.length > refused);
  if (asker.rejected.length > refused) throw new Error(`takeback refused: ${JSON.stringify(asker.rejected.at(-1))}`);
  other.send({ type: "RespondTakeback", data: { approve: true } });
  await asker.until("the takeback approved", () => asker.seen.filter((t) => t === "TakebackResolved").length > resolved);
}

const PREFERENCES = new Set(["CancelAutoPass", "SetPhaseStops", "SetPriorityPassingMode", "SetPriorityYield", "SetMayTriggerAutoChoice", "SetReplacementAutoChoice", "SetTriggerOrderTemplate", "ReorderHand"]);
/**
 * Which act lines a log's takeback markers flag, by the rule the exporter and Blind Review share
 * (server-core decision_log.rs `mark_taken_back`). A marker that counts what it undid (`undone`)
 * flags the last that many rows not already taken back. One that only names the requester flags
 * the requester's last action that changed the game, and everything after it; a row an earlier
 * takeback already undid is not that last action. Returns one flag per act line.
 */
function takenBack(lines: Line[]): boolean[] {
  const rows: Array<{ actor: number; type: string; flagged: boolean }> = [];
  for (const l of lines) {
    if (l.t === "act") rows.push({ actor: Number(l.actor), type: String((l.action as GameAction).type), flagged: false });
    if (l.t !== "takeback" || l.toTurn !== undefined) continue;
    let from = -1;
    if (typeof l.undone === "number") {
      let left = l.undone;
      if (left > 0) from = 0;
      for (let i = rows.length - 1; i >= 0 && left > 0; i--) if (!rows[i].flagged && --left === 0) from = i;
    } else if (typeof l.requester === "number") {
      for (let i = rows.length - 1; i >= 0; i--) if (rows[i].actor === l.requester && !rows[i].flagged && !PREFERENCES.has(rows[i].type)) { from = i; break; }
    }
    if (from >= 0) for (let i = from; i < rows.length; i++) rows[i].flagged = true;
  }
  return rows.map((r) => r.flagged);
}

test.describe("decision log of a short game", () => {
  let server: RunningServer;
  let dir: string;
  test.beforeAll(async () => {
    dir = mkdtempSync(join(tmpdir(), "sd-decisions-"));
    server = await startServer({ PHASE_DECISIONS_DIR: dir });
  });
  test.afterAll(async () => { await server?.stop(); });

  test("the log attributes each action to the seat that took it, and ends with the match", async () => {
    const { a, b, code } = await game(server);
    try {
      await toLandDrop(a, b);
      await a.play(a.legal.find((x) => x.type === "PlayLand")!);
      a.send({ type: "Concede" });
      await a.until("the match over", () => a.state?.waiting_for.type === "GameOver" || a.gameOver !== null);
      const lines = await closedLog(dir, code, "plain");
      expect(lines[0]).toMatchObject({ t: "start", v: 2, host: "server", game: code, match: "bo1" });
      const acts = lines.filter((l) => l.t === "act");
      const keeps = acts.filter((l) => (l.action as GameAction).type === "MulliganDecision");
      expect(keeps.map((l) => l.actor)).toEqual([a.player, b.player]);
      expect(acts.filter((l) => (l.action as GameAction).type === "PlayLand").map((l) => l.actor)).toEqual([a.player]);
      // Every act can be replayed: a snapshot comes before the first one.
      expect(lines.findIndex((l) => l.t === "snap")).toBeLessThan(lines.findIndex((l) => l.t === "act"));
      const end = lines.at(-1)!;
      expect((end.seats as Array<{ player: string }>).map((s) => s.player)).toEqual(a.player === 0 ? ["Ana", "Ben"] : ["Ben", "Ana"]);
      expect((end.games as Array<{ winner: number }>)[0].winner).toBe(b.player);
    } finally {
      a.close();
      b.close();
    }
  });

  test("two takebacks in a row: the log's readers flag every action the second one undid", async () => {
    const { a, b, code } = await game(server);
    try {
      await toLandDrop(a, b);
      const battlefield = () => a.state?.battlefield.length ?? -1;
      await a.play(a.legal.find((x) => x.type === "PlayLand")!);
      expect(battlefield()).toBe(1);
      await a.until("Ana's priority after the land", () => a.mine());
      await a.play({ type: "PassPriority" });
      // First takeback: Ana's pass comes back. Second, at once: her land drop comes back too.
      await takeback(a, b);
      await a.until("the pass undone", () => a.mine() && battlefield() === 1);
      await takeback(a, b);
      await a.until("the land back in hand", () => battlefield() === 0);
      expect(a.state?.players[a.player].hand.length).toBe(7);
      // Ana does something else instead, and the match ends.
      await a.until("Ana's priority again", () => a.mine());
      await a.play({ type: "PassPriority" });
      a.send({ type: "Concede" });
      await a.until("the match over", () => a.state?.waiting_for.type === "GameOver" || a.gameOver !== null);

      const lines = await closedLog(dir, code, "two-takebacks");
      const acts = lines.filter((l) => l.t === "act");
      const types = acts.map((l) => `${l.actor}:${(l.action as GameAction).type}`);
      const markers = lines.filter((l) => l.t === "takeback");
      expect(markers).toHaveLength(2);
      const flags = takenBack(lines);
      const land = types.indexOf(`${a.player}:PlayLand`);
      expect(land).toBeGreaterThanOrEqual(0);
      // The land drop was taken back (it is in Ana's hand again), so its row must say so.
      expect({ types, flags, markers: markers.map(({ ts: _ts, ...m }) => m) }).toMatchObject({ flags: flags.map((f, i) => (i === land ? true : f)) });
    } finally {
      a.close();
      b.close();
    }
  });

  test("both players look at their opening hands at once: each keep is logged with that player's own think time", async () => {
    const code = nextCode();
    const a = await ProtocolSeat.connect(server.url, "Ana");
    const b = await ProtocolSeat.connect(server.url, "Ben");
    try {
      await a.host(deck, { code });
      await b.join(code, deck);
      await a.until("the game", () => a.state !== null);
      await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
      for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
      // Both hands are dealt now. Ana thinks for 1.2 s, Ben for 1.5 s.
      const dealt = Date.now();
      await new Promise((r) => setTimeout(r, 1_200));
      await a.play(KEEP);
      await b.until("Ana's keep", () => b.revision >= a.revision);
      await new Promise((r) => setTimeout(r, Math.max(0, 1_500 - (Date.now() - dealt))));
      const benThought = Date.now() - dealt;
      await b.play(KEEP);
      await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");
      a.send({ type: "Concede" });
      await a.until("the match over", () => a.state?.waiting_for.type === "GameOver" || a.gameOver !== null);

      const lines = await closedLog(dir, code, "simultaneous-keeps");
      const keeps = lines.filter((l) => l.t === "act" && (l.action as GameAction).type === "MulliganDecision");
      const ms = Object.fromEntries(keeps.map((l) => [l.actor === a.player ? "Ana" : "Ben", Number(l.ms)]));
      expect(ms.Ana).toBeGreaterThan(1_000);
      // Ben had his hand for 1.5 s before he kept.
      expect({ benThought, ...ms }).toMatchObject({ Ben: expect.closeTo(benThought, -2.5) });
    } finally {
      a.close();
      b.close();
    }
  });
});

test.describe("think time under the hidden pass hold", () => {
  let server: RunningServer;
  let dir: string;
  test.beforeAll(async () => {
    dir = mkdtempSync(join(tmpdir(), "sd-decisions-"));
    // The team server's setting: answers to an opposing spell land no sooner than 1 s after the window opened.
    server = await startServer({ PHASE_DECISIONS_DIR: dir, PHASE_PASS_FLOOR_MS: "1000" });
  });
  test.afterAll(async () => { await server?.stop(); });

  test("a pass answered at once is logged with the player's own think time, not the hold", async () => {
    const { a, b, code } = await game(server, { sandbox: true });
    try {
      await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: a.player } });
      await a.debug({ type: "CreateCard", data: { card_name: "Opt", owner: a.player, zone: "Hand", count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
      await a.debug({ type: "AddMana", data: { player_id: a.player, mana: ["Blue"] } });
      await a.until("Ana can cast Opt", () => a.mine() && a.legal.some((x) => x.type === "CastSpell"));
      // Ben answers the moment he is asked, as a player with nothing to do does.
      let askedAt = 0;
      let answeredAfter = -1;
      const benAnswers = (async () => {
        await b.until("Ben's window on Opt", () => b.state?.waiting_for.type === "Priority" && b.mine() && (b.state?.stack.length ?? 0) > 0, 30_000);
        askedAt = Date.now();
        b.act({ type: "PassPriority" });
        answeredAfter = Date.now() - askedAt;
      })();
      await a.play(a.legal.find((x) => x.type === "CastSpell")!);
      // Finish the cast however the engine asks (payment), until Opt is on the stack and Ana has priority back.
      for (let i = 0; i < 6 && !(a.state?.waiting_for.type === "Priority" && (a.state?.stack.length ?? 0) > 0); i++) {
        await a.until("Ana's next cast step", () => a.mine());
        const step = a.legal.find((x) => x.type !== "CancelCast" && x.type !== "PassPriority");
        if (!step) break;
        await a.play(step);
      }
      await a.until("Opt on the stack, Ana to act", () => a.mine() && (a.state?.stack.length ?? 0) > 0);
      await a.play({ type: "PassPriority" });
      await benAnswers;
      await a.until("Opt resolved", () => (a.state?.stack.length ?? 1) === 0, 30_000);
      a.send({ type: "Concede" });
      await a.until("the match over", () => a.state?.waiting_for.type === "GameOver" || a.gameOver !== null);

      const lines = await closedLog(dir, code, "pass-hold");
      const pass = lines.filter((l) => l.t === "act" && l.actor === b.player && (l.action as GameAction).type === "PassPriority").at(-1);
      expect(pass, "Ben's pass is in the log").toBeTruthy();
      expect(answeredAfter).toBeLessThan(200);
      // Ben took a few milliseconds. The log should not say a second.
      expect(Number(pass!.ms)).toBeLessThan(500);
    } finally {
      a.close();
      b.close();
    }
  });
});
