import { test, expect } from "@playwright/test";
import { createHmac } from "node:crypto";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction, type GameState, type Received } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Adversarial review 2026-12-18, area "hidden-live", finding HL-01.
 *
 * "A play the player backs out of is never shown" (server_core::cast_hold). After a cancelled
 * cast the server sends the other seat and spectators the real state again (CastView::Withdrawn),
 * and that state still records the cancel: `cancelled_casts` holds an entry until the caster next
 * passes, and `next_spell_announcement` has moved on for the rest of the game. A teammate reading
 * the frames learns that the other seat picked a spell up in this window and put it back.
 *
 * Protocol-only: run with E2E_NO_WEB=1.
 */

const TOKEN = "review-e2e-token";
const deck = { main: copies([60, "Mountain"]) };
const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
const ticket = (game: string, name: string, expires = Date.now() + 4 * 60_000): string =>
  `v1.${expires}.${createHmac("sha256", TOKEN).update(`phase-spectate.v1\n${game}\n${expires}\n${name}`).digest("hex")}.${name}`;

let server: RunningServer;
test.beforeAll(async () => { server = await startServer({ PHASE_WORKSPACE_TOKEN: TOKEN }); });
test.afterAll(async () => { await server?.stop(); });

async function create(host: ProtocolSeat, card_name: string, owner: number, zone: string): Promise<void> {
  await host.debug({ type: "CreateCard", data: { card_name, owner, zone, count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" } });
}

interface Table { a: ProtocolSeat; b: ProtocolSeat; watcher: ProtocolSeat; code: string }

/** Ana hosts a sandbox game, Ben joins, both keep; a spectator watches. All protocol seats. */
async function table(): Promise<Table> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben");
  const watcher = await ProtocolSeat.connect(server.url, "Cy");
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
    watcher.send({ type: "SpectatorJoin", data: { game_code: code, ticket: ticket(code, "Cy") } });
    await watcher.until("the spectator's board", () => watcher.state !== null);
  } catch (error) {
    for (const s of [a, b, watcher]) s.close();
    throw error;
  }
  return { a, b, watcher, code };
}

/** What a recorded state says about casts that were started and not made. */
function traces(state: GameState): { cancelled: unknown[]; announcements: number } {
  const s = state as unknown as { cancelled_casts?: unknown[]; next_spell_announcement?: number };
  return { cancelled: s.cancelled_casts ?? [], announcements: s.next_spell_announcement ?? 0 };
}

test("a cast the other seat backs out of leaves no trace in the opponent's or a spectator's state", async () => {
  const { a, b, watcher } = await table();
  try {
    // Ana's turn: she has a creature spell on the stack, Ben holds priority with Shock and a Mountain.
    await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: a.player } });
    await create(a, "Mountain", b.player, "Battlefield");
    await create(a, "Grizzly Bears", a.player, "Battlefield");
    await create(a, "Shock", b.player, "Hand");
    await a.until("Ana's priority", () => a.mine() && a.state?.waiting_for.type === "Priority");
    await a.play({ type: "PassPriority" });
    await b.until("Ben's priority with Shock in hand", () => b.mine() && b.state?.waiting_for.type === "Priority" && b.objectsNamed("Shock", "Hand").length === 1);
    await a.until("Ana caught up", () => a.revision === b.revision, 3_000).catch(() => {});
    await watcher.until("the spectator caught up", () => watcher.revision === b.revision, 3_000).catch(() => {});

    const before = traces(a.state!);
    expect(before.cancelled, "nothing cancelled before Ben picks the card up").toEqual([]);
    const anaSeen: Received[] = a.record();
    const watcherSeen: Received[] = watcher.record();

    // Ben picks Shock up, gets as far as choosing its target, and puts it back.
    const shock = b.objectsNamed("Shock", "Hand")[0].id;
    const cast = b.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === shock);
    if (!cast) throw new Error(`no cast of Shock offered: ${JSON.stringify(b.legal).slice(0, 300)}`);
    await b.play({ type: "CastSpell", data: { ...(cast.data as object), payment_mode: { type: "Manual" } } });
    await b.until("Shock's target", () => b.state?.waiting_for.type === "TargetSelection");
    await b.play({ type: "CancelCast" });
    await b.until("Ben's priority again", () => b.state?.waiting_for.type === "Priority" && b.mine());
    expect(b.objectsNamed("Shock", "Hand").length, "the card is back in Ben's hand").toBe(1);
    await a.until("Ana caught up", () => a.revision === b.revision, 3_000).catch(() => {});
    await watcher.until("the spectator caught up", () => watcher.revision === b.revision, 3_000).catch(() => {});

    // The existing hidden-cast spec's checks still hold: nothing of the card itself is shown.
    for (const seen of [anaSeen, watcherSeen]) {
      expect(JSON.stringify(seen), "the card's name stays hidden").not.toContain("Shock");
      for (const { state, events, log } of seen) {
        expect(state.stack.length).toBe(0);
        expect(events).toEqual([]);
        expect(log).toEqual([]);
      }
    }
    console.log(`HL-01 evidence: Ana got ${anaSeen.length} snapshots for the backed-out cast; last: ${JSON.stringify(traces(anaSeen.at(-1)!.state))}; before: ${JSON.stringify(before)}; spectator last: ${JSON.stringify(traces(watcherSeen.at(-1)!.state))}`);

    // The bug: the state the others are sent once the cast is withdrawn still says a cast was cancelled.
    const after = traces(a.state!);
    const watched = traces(watcher.state!);
    expect.soft(after.cancelled, "Ana's state lists no cancelled cast").toEqual([]);
    expect.soft(after.announcements, "Ana's state counts no spell announcement for a spell never cast").toBe(before.announcements);
    expect.soft(watched.cancelled, "the spectator's state lists no cancelled cast").toEqual([]);
    expect.soft(watched.announcements, "the spectator's state counts no announcement").toBe(before.announcements);
  } finally {
    for (const s of [a, b, watcher]) s.close();
  }
});

test("a backed-out cast of a card everyone can see does not tell the others which card was picked up", async () => {
  const { a, b, watcher } = await table();
  try {
    // Ben's turn: Think Twice (flashback {2}{U}) in his graveyard beside a second flashback card, three Islands.
    await a.debug({ type: "SetPhase", data: { phase: "PreCombatMain", active_player: b.player } });
    for (let i = 0; i < 3; i++) await create(a, "Island", b.player, "Battlefield");
    await create(a, "Think Twice", b.player, "Graveyard");
    await create(a, "Faithless Looting", b.player, "Graveyard");
    await b.until("Ben's priority with Think Twice in the graveyard", () => b.mine() && b.state?.waiting_for.type === "Priority" && b.objectsNamed("Think Twice", "Graveyard").length === 1);
    await a.until("Ana caught up", () => a.revision === b.revision, 3_000).catch(() => {});
    await watcher.until("the spectator caught up", () => watcher.revision === b.revision, 3_000).catch(() => {});
    const before = traces(a.state!);

    const card = b.objectsNamed("Think Twice", "Graveyard")[0].id;
    const cast = b.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === card);
    if (!cast) throw new Error(`no flashback of Think Twice offered: ${JSON.stringify(b.legal).slice(0, 400)}`);
    await b.play({ type: "CastSpell", data: { ...(cast.data as object), payment_mode: { type: "Manual" } } });
    await b.until("a step of the cast", () => b.state?.waiting_for.type !== "Priority");
    const stoppedAt = b.state!.waiting_for.type;
    await b.play({ type: "CancelCast" });
    await b.until("Ben's priority again", () => b.state?.waiting_for.type === "Priority" && b.mine());
    expect(b.objectsNamed("Think Twice", "Graveyard").length, "the card is back in Ben's graveyard").toBe(1);
    await a.until("Ana caught up", () => a.revision === b.revision, 3_000).catch(() => {});
    await watcher.until("the spectator caught up", () => watcher.revision === b.revision, 3_000).catch(() => {});

    const after = traces(a.state!);
    const watched = traces(watcher.state!);
    const named = (ids: unknown[]) => ids.map((id) => a.state!.objects[String(id)]?.name ?? `#${String(id)}`);
    console.log(`HL-01 evidence (public card): Ben stopped at ${stoppedAt} and cancelled; Think Twice is object ${card}; Ana's cancelled_casts ${JSON.stringify(after.cancelled)} = ${JSON.stringify(named(after.cancelled))}; spectator's ${JSON.stringify(watched.cancelled)}; before ${JSON.stringify(before)}`);
    expect.soft(after.cancelled, "Ana's state lists no cancelled cast").toEqual([]);
    expect.soft(watched.cancelled, "the spectator's state lists no cancelled cast").toEqual([]);
  } finally {
    for (const s of [a, b, watcher]) s.close();
  }
});
