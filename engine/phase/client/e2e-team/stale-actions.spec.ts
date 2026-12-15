import { test, expect } from "@playwright/test";
import fc from "fast-check";

import { ProtocolSeat, copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";
import { nextCode } from "./harness/game";

/*
 * Stale actions over the real server. Two protocol seats play random legal
 * actions; between moves, one seat re-sends an action it made earlier, against
 * the revision it made it on (a double click, a slow network, a reconnect
 * replaying its queue). The server must refuse every one of them and leave the
 * game where it was. Mulligans are covered in simultaneous.spec.ts.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

// Info-level server log, attached to the report if the walk fails (CI-only hangs, 2026-12-15).
test.beforeAll(async () => { server = await startServer({ RUST_LOG: "info" }); });
test.afterAll(async () => { await server?.stop(); });

const KEEP = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
const NEVER = new Set(["Concede", "ConcedeMatch"]);
/** phase-server's STALE_ACTION_REJECTION. */
const STALE = "The game moved on before that click arrived";

/** Wait until both seats have seen the same, newest revision. */
async function settle(a: ProtocolSeat, b: ProtocolSeat): Promise<void> {
  await a.until("both seats caught up", () => a.revision === b.revision, 3_000).catch(() => {});
}

/** The walk's last moves, for the failure report. */
const trail: string[] = [];
function note(line: string): void {
  trail.push(`${new Date().toISOString()} ${line}`);
  if (trail.length > 60) trail.shift();
}

// Runs after a failure or a test timeout too, and before afterAll removes the server's log.
// eslint-disable-next-line no-empty-pattern -- Playwright passes testInfo second
test.afterEach(async ({}, info) => {
  if (info.status === info.expectedStatus) return;
  await info.attach("walk trail", { body: trail.join("\n"), contentType: "text/plain" });
  await info.attach("server log", { body: server.output().split("\n").slice(-400).join("\n"), contentType: "text/plain" });
  console.log(`walk trail (last ${trail.length}):\n${trail.join("\n")}`);
  console.log(`server log tail:\n${server.output().split("\n").slice(-60).join("\n")}`);
});

interface Sent { seat: "a" | "b"; action: GameAction; revision: number }

test("an action re-sent against an old revision is always refused", async () => {
  test.slow();
  const stops: string[] = [];
  let replays = 0;
  let moves = 0;
  const step = fc.record({ pick: fc.nat(), replay: fc.option(fc.nat(), { freq: 3 }) });
  trail.length = 0;
  await fc.assert(
    fc.asyncProperty(fc.array(step, { minLength: 10, maxLength: 30 }), async (steps) => {
      const code = nextCode();
      const a = await ProtocolSeat.connect(server.url, "Ana");
      const b = await ProtocolSeat.connect(server.url, "Ben").catch((error: unknown) => {
        a.close();
        throw error;
      });
      const seats = { a, b };
      try {
        await a.host(deck, { code, sandbox: true });
        await b.join(code, deck);
        await a.until("the game", () => a.state !== null);
        await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
        for (const s of [a, b]) {
          await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
          await settle(a, b); // keep against the revision with the other seat's keep in it
          await s.play(KEEP);
        }
        await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");
        // Give both players creatures to cast, so the walk has more than lands and passes.
        for (const owner of [a.player, b.player]) {
          await a.debug({ type: "CreateCard", data: { card_name: "Llanowar Elves", owner, zone: "Hand", count: 2, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
          await a.debug({ type: "CreateCard", data: { card_name: "Grizzly Bears", owner, zone: "Hand", count: 2, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
        }
        const sent: Sent[] = [];
        for (const { pick, replay } of steps) {
          if (replay !== null && sent.length > 0) {
            const old = sent[replay % sent.length];
            const seat = seats[old.seat];
            await seat.until("caught up", () => seat.revision >= a.revision && seat.revision >= b.revision, 3_000).catch(() => {});
            const before = Math.max(a.revision, b.revision);
            const refusals = seat.rejected.length;
            note(`${old.seat} replays ${JSON.stringify(old.action)} @${old.revision} (now a=${a.revision} b=${b.revision})`);
            seat.act(old.action, old.revision);
            await seat.until(`a refusal of the stale ${old.action.type}`, () => seat.rejected.length > refusals || seat.revision > before, 3_000).catch(() => {});
            replays++;
            expect(Math.max(a.revision, b.revision), `stale ${JSON.stringify(old.action)} from revision ${old.revision} was applied`).toBe(before);
            // Refused as stale, not for some other reason (wrong player, illegal now).
            expect(JSON.stringify(seat.rejected.at(-1) ?? null), `stale ${old.action.type} was not refused as stale`).toContain(STALE);
          }
          await settle(a, b);
          const who = a.mine() ? "a" : b.mine() ? "b" : null;
          if (who === null) {
            stops.push(`nobody to act at ${a.state?.waiting_for.type}`);
            break;
          }
          const seat = seats[who];
          const options = seat.legal.filter((x) => !NEVER.has(x.type));
          if (options.length === 0) {
            stops.push(`no legal action at ${seat.state?.waiting_for.type}`);
            break;
          }
          const action = options[pick % options.length];
          const revision = seat.revision;
          note(`${who} plays ${JSON.stringify(action)} @${revision} (a=${a.revision} b=${b.revision}, ${seat.state?.waiting_for.type})`);
          await seat.play(action);
          sent.push({ seat: who, action, revision });
          moves++;
        }
      } finally {
        a.close();
        b.close();
      }
    }),
    { numRuns: 6, seed: Number(process.env.FC_SEED ?? 20261215), endOnFailure: true },
  );
  // The walk must actually play: a harness that stops at once would pass vacuously.
  console.log(`stale-actions: ${moves} moves, ${replays} stale replays; early stops: ${stops.join("; ") || "none"}`);
  expect(moves).toBeGreaterThan(30);
  expect(replays).toBeGreaterThan(20);
});
