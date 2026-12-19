import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { test, expect } from "@playwright/test";

import { nextCode } from "./harness/game";
import { ProtocolSeat, copies, type GameAction, type GameState, type Received } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Whole-table review 2026-12-18, takebacks. Protocol-only (E2E_NO_WEB=1): two
 * raw seats against the real server, with decision logs on and the review
 * endpoints mounted, as the team deployment runs it.
 *
 * Each test asserts the behaviour a player should get. They failed on
 * 749cb7f0 and pass with the fixes (TB-01, TB-02, TB-04, TB-05, TB-07).
 */

const TOKEN = "review-takebacks-token";
const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
const PASS: GameAction = { type: "PassPriority" };
const forests = { main: copies([60, "Forest"]) };

let server: RunningServer;
/** Outside the server's data directory, so it is known before the server starts. */
const decisionsDir = mkdtempSync(join(tmpdir(), "review-tb-decisions-"));

test.beforeAll(async () => {
  server = await startServer({ PHASE_WORKSPACE_TOKEN: TOKEN, PHASE_DECISIONS_DIR: decisionsDir, RUST_LOG: "info" });
});
test.afterAll(async () => {
  await server?.stop();
  rmSync(decisionsDir, { recursive: true, force: true });
});

interface Seats { a: ProtocolSeat; b: ProtocolSeat; code: string }

/** Ana hosts and takes the play, Ben joins, both keep seven. */
async function seated(opts: { sandbox: boolean; keep?: boolean }): Promise<Seats> {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben").catch((error: unknown) => { a.close(); throw error; });
  try {
    await a.host(forests, { code, sandbox: opts.sandbox });
    await b.join(code, forests);
    await a.until("the game", () => a.state !== null);
    await a.until("the play/draw choice or the opening", () => a.state?.waiting_for.type !== "ChooseStartingPlayer" || a.waitingSeat() !== null);
    if (a.state?.waiting_for.type === "ChooseStartingPlayer") {
      await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    }
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
    if (opts.keep !== false) {
      // Ben keeps first, then Ana (against a revision that has Ben's keep).
      await b.play(KEEP);
      await a.until("Ben's keep", () => a.revision >= b.revision);
      await a.play(KEEP);
      await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");
    }
    return { a, b, code };
  } catch (error) {
    a.close();
    b.close();
    throw error;
  }
}

async function settle(a: ProtocolSeat, b: ProtocolSeat): Promise<void> {
  await a.until("both seats caught up", () => a.revision === b.revision, 5_000).catch(() => {});
}

function count(seat: ProtocolSeat, type: string): number {
  return seat.seen.filter((t) => t === type).length;
}

/** `asker` asks for a takeback and `voter` says yes; resolves when both have the notice. */
async function takeback(asker: ProtocolSeat, voter: ProtocolSeat): Promise<void> {
  const asked = count(voter, "TakebackRequested");
  const resolved = count(asker, "TakebackResolved");
  const refused = asker.rejected.length;
  asker.send({ type: "RequestTakeback" });
  await voter.until("the takeback request", () => count(voter, "TakebackRequested") > asked || asker.rejected.length > refused);
  if (asker.rejected.length > refused) throw new Error(`takeback refused: ${JSON.stringify(asker.rejected.at(-1))}`);
  voter.send({ type: "RespondTakeback", data: { approve: true } });
  await asker.until("the takeback's answer", () => count(asker, "TakebackResolved") > resolved);
  await settle(asker, voter);
}

/** `seat` passes until `done`, never past a point where it could do `stopAt`. */
async function passUntil(seat: ProtocolSeat, other: ProtocolSeat, what: string, done: () => boolean): Promise<void> {
  const deadline = Date.now() + 30_000;
  while (!done()) {
    if (Date.now() > deadline) throw new Error(`timed out passing until ${what}: ${JSON.stringify(seat.state?.waiting_for)} phase ${seat.state?.phase} turn ${seat.state?.turn_number}`);
    for (const s of [seat, other]) {
      if (done()) break;
      if (s.mine() && s.state?.waiting_for.type === "Priority") await s.play(PASS).catch(() => undefined);
      else if (s.mine() && s.state?.waiting_for.type === "DeclareAttackers") await s.play({ type: "DeclareAttackers", data: { attacks: [] } }).catch(() => undefined);
    }
    await settle(seat, other);
    await new Promise((r) => setTimeout(r, 30));
  }
}

function landPlay(seat: ProtocolSeat): GameAction | undefined {
  return seat.legal.find((x) => x.type === "PlayLand");
}

function battlefieldOf(state: GameState, player: number): string[] {
  return state.battlefield.map((id) => state.objects[String(id)]).filter((o) => o?.controller === player).map((o) => o.name);
}

test("takebacks asked for during the first turn never go back into the opening hands", async () => {
  const { a, b } = await seated({ sandbox: false });
  try {
    // Ana, on the play, reaches her main phase and plays a land. Ben passes at each of his
    // windows on the way (his table does so for him where he has no stop): he has seen her first play.
    await passUntil(a, b, "Ana's land drop", () => a.mine() && landPlay(a) !== undefined);
    await a.play(landPlay(a)!);
    await settle(a, b);
    expect(battlefieldOf(b.state!, a.player)).toEqual(["Forest"]);
    expect(b.state!.turn_number).toBe(1);

    // Ben asks for a takeback, and again, as often as the server lets him;
    // Ana, told each time only "roll back to right before their last action", says yes.
    let approved = 0;
    for (let k = 0; k < 12 && a.state!.waiting_for.type !== "MulliganDecision"; k++) {
      const refused = b.rejected.length;
      const asked = count(a, "TakebackRequested");
      b.send({ type: "RequestTakeback" });
      await a.until("the request or its refusal", () => count(a, "TakebackRequested") > asked || b.rejected.length > refused);
      if (b.rejected.length > refused) break;
      const resolved = count(b, "TakebackResolved");
      a.send({ type: "RespondTakeback", data: { approve: true } });
      await b.until("the answer", () => count(b, "TakebackResolved") > resolved);
      await settle(a, b);
      approved++;
    }
    console.log(`opening: ${approved} takebacks approved; now ${a.state!.waiting_for.type} ${JSON.stringify(a.state!.waiting_for.data).slice(0, 200)}`);
    // The server runs out of plays of Ben's to take back while the game is
    // still in its first turn: it never restores the opening-hand decision,
    // with both keeps undone and Ana's first turn already seen.
    expect(a.state!.waiting_for.type, `after ${approved} approved takebacks the game is back at the opening hands`).not.toBe("MulliganDecision");
  } finally {
    a.close();
    b.close();
  }
});

interface IndexEntry { ordinal: number; actor: number; turn: number; label: string; taken_back?: boolean; verified: boolean }

async function reviewIndex(code: string): Promise<IndexEntry[]> {
  const path = join(decisionsDir, `${code}.jsonl`);
  expect(existsSync(path), `the decision log ${path}`).toBe(true);
  const http = server.url.replace(/^ws/, "http").replace(/\/ws$/, "");
  const response = await fetch(`${http}/review/index`, { method: "POST", headers: { Authorization: `Bearer ${TOKEN}` }, body: readFileSync(path) });
  expect(response.status, await response.clone().text()).toBe(200);
  return ((await response.json()) as { decisions: IndexEntry[] }).decisions;
}

test("two takebacks in a row: the decision log marks both undone plays as taken back", async () => {
  const { a, b, code } = await seated({ sandbox: false });
  try {
    // Turn 2, Ben's main phase: he plays a land, then passes.
    await passUntil(a, b, "Ben's land drop", () => b.mine() && b.state?.active_player === b.player && landPlay(b) !== undefined);
    await b.play(landPlay(b)!);
    await settle(a, b);
    expect(battlefieldOf(a.state!, b.player)).toEqual(["Forest"]);
    await b.until("Ben's priority after the land", () => b.mine() && b.state?.waiting_for.type === "Priority");
    await b.play(PASS);
    await settle(a, b);

    // First takeback: the pass comes back. Second, asked at once: the land too.
    await takeback(b, a);
    expect(battlefieldOf(a.state!, b.player), "reach guard: the first takeback undid only the pass").toEqual(["Forest"]);
    await takeback(b, a);
    expect(battlefieldOf(a.state!, b.player), "reach guard: the second takeback undid the land").toEqual([]);

    // The game goes on: Ben plays the land again (the play that counts).
    await b.until("Ben's land drop again", () => b.mine() && landPlay(b) !== undefined);
    await b.play(landPlay(b)!);
    await settle(a, b);

    const decisions = await reviewIndex(code);
    const bensLands = decisions.filter((d) => d.actor === b.player && /Forest/.test(d.label));
    const summary = decisions.map((d) => `${d.ordinal}:P${d.actor}:${d.label}${d.taken_back ? " [taken back]" : ""}`).join(" | ");
    expect(bensLands.length, summary).toBe(2);
    // The first land play was undone by the second takeback; only the last one was played.
    expect(bensLands.map((d) => d.taken_back === true), summary).toEqual([true, false]);
  } finally {
    a.close();
    b.close();
  }
});

/** What `seen` shows of a play Ana has not finished: anything that gives it away. */
function giveaways(seen: Received[], ana: number, handSize: number, forest: number): string[] {
  const found: string[] = [];
  for (const [i, { state, events, log }] of seen.entries()) {
    if (state.stack.length > 0) found.push(`#${i}: a stack of ${state.stack.length}`);
    if (state.objects[String(forest)]?.tapped) found.push(`#${i}: the Forest tapped`);
    if (state.players[ana].hand.length !== handSize) found.push(`#${i}: Ana's hand at ${state.players[ana].hand.length}`);
    if (state.waiting_for.type !== "Priority") found.push(`#${i}: waiting for ${state.waiting_for.type}`);
    if ((state as { pending_cast?: unknown }).pending_cast) found.push(`#${i}: a pending cast`);
    if (events.length > 0 || log.length > 0) found.push(`#${i}: ${events.length} events, ${log.length} log lines`);
  }
  return found;
}

test("a cast the opponent has not been shown is not announced by a takeback request", async () => {
  const { a, b } = await seated({ sandbox: true });
  try {
    const debug = (type: string, data: unknown) => a.debug({ type, data });
    await debug("SetPhase", { phase: "PreCombatMain", active_player: a.player });
    for (const [card_name, zone] of [["Forest", "Battlefield"], ["Forest", "Battlefield"], ["Grizzly Bears", "Hand"]] as const) {
      await debug("CreateCard", { card_name, owner: a.player, zone, count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" });
    }
    await a.until("Ana's priority with the Bears", () => a.mine() && a.objectsNamed("Grizzly Bears", "Hand").length === 1);
    await settle(a, b);
    const bears = a.objectsNamed("Grizzly Bears", "Hand")[0].id;
    const forest = a.objectsNamed("Forest", "Battlefield")[0].id;
    const handSize = a.state!.players[a.player].hand.length;
    const cast = a.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === bears);
    expect(cast, JSON.stringify(a.legal).slice(0, 300)).toBeTruthy();

    const seen = b.record();
    // Ana picks the Bears up to pay by hand: the cast waits at its payment, unseen by Ben.
    await a.play({ type: "CastSpell", data: { ...(cast!.data as object), payment_mode: { type: "Manual" } } });
    await a.until("the payment", () => a.state?.waiting_for.type !== "Priority");
    await settle(a, b);
    expect(giveaways(seen, a.player, handSize, forest), "reach guard: Ben has been shown nothing so far").toEqual([]);

    // Ana presses Take back (offered while she pays).
    const refused = a.rejected.length;
    a.send({ type: "RequestTakeback" });
    await a.until("the request's fate", () => count(b, "TakebackRequested") > 0 || a.rejected.length > refused, 5_000).catch(() => undefined);
    // Ben must not be asked about a play he cannot see.
    expect(count(b, "TakebackRequested"), "Ben was asked to approve a takeback of a play he was never shown").toBe(0);
  } finally {
    a.close();
    b.close();
  }
});

test("a spell picked up and put back stays unseen when its caster then takes back", async () => {
  const { a, b } = await seated({ sandbox: true });
  try {
    const debug = (type: string, data: unknown) => a.debug({ type, data });
    await debug("SetPhase", { phase: "PreCombatMain", active_player: a.player });
    for (const [card_name, zone] of [["Forest", "Battlefield"], ["Forest", "Battlefield"], ["Grizzly Bears", "Hand"]] as const) {
      await debug("CreateCard", { card_name, owner: a.player, zone, count: 1, attach_to: null, run_etb: false, nonlegendary: false, creation_kind: "Card" });
    }
    await a.until("Ana's priority with the Bears", () => a.mine() && a.objectsNamed("Grizzly Bears", "Hand").length === 1);
    await settle(a, b);
    const bears = a.objectsNamed("Grizzly Bears", "Hand")[0].id;
    const forest = a.objectsNamed("Forest", "Battlefield")[0].id;
    const handSize = a.state!.players[a.player].hand.length;
    const cast = a.legal.find((x) => x.type === "CastSpell" && (x.data as { object_id: number }).object_id === bears);
    expect(cast, JSON.stringify(a.legal).slice(0, 300)).toBeTruthy();

    const seen = b.record();
    // Ana picks the Bears up, thinks, and puts them back: Ben is shown none of it.
    await a.play({ type: "CastSpell", data: { ...(cast!.data as object), payment_mode: { type: "Manual" } } });
    await a.until("the payment", () => a.state?.waiting_for.type !== "Priority");
    await a.play({ type: "CancelCast" });
    await a.until("Ana's priority again", () => a.mine() && a.state?.waiting_for.type === "Priority");
    await settle(a, b);
    expect(giveaways(seen, a.player, handSize, forest), "reach guard: Ben has been shown nothing so far").toEqual([]);
    expect(JSON.stringify(seen).includes("Grizzly Bears"), "reach guard: Ben has not been sent the card's name").toBe(false);

    // Ana presses Take back (say, for something earlier) and Ben says yes.
    // The steps of the play she backed out of are gone: the takeback goes
    // to a play of hers from before it, or is refused if there is none.
    await takeback(a, b).catch((error: unknown) => {
      if (!/takeback refused/.test(String(error))) throw error;
    });
    await settle(a, b);
    const after = seen.slice();
    const shown: string[] = [];
    for (const [i, { state }] of after.entries()) {
      if (state.stack.length > 0) shown.push(`#${i}: a stack of ${state.stack.length}`);
      // The takeback may go back to before the Bears were made (her last play
      // of her own): a smaller hand then is the rewind, not the cast.
      if (state.players[a.player].hand.length > handSize) shown.push(`#${i}: Ana's hand at ${state.players[a.player].hand.length}`);
      if (state.waiting_for.type !== "Priority") shown.push(`#${i}: waiting for ${state.waiting_for.type}`);
      if ((state as { pending_cast?: unknown }).pending_cast) shown.push(`#${i}: a pending cast`);
    }
    const j = (x: unknown, n: number) => String(JSON.stringify(x)).slice(0, n);
    const view = (after.find((r) => r.state.stack.length > 0) ?? after.at(-1)!).state as unknown as { stack: Array<{ id?: number; source_id?: number }>; objects: Record<string, unknown>; pending_cast?: unknown; waiting_for: unknown };
    const onStack = view.stack[0];
    console.log(`Ben's view of it: stack ${j(view.stack, 500)} | card ${j(view.objects[String(bears)], 700)} | stack object ${j(onStack ? view.objects[String(onStack.source_id ?? onStack.id)] : null, 700)} | pending ${j(view.pending_cast, 500)} ... cost ${String(JSON.stringify(view.pending_cast)).replace(/^.*"cost":/, "").slice(0, 500)} | waiting ${j(view.waiting_for, 400)}`);
    console.log(`cancel then takeback: Ana is at ${a.state!.waiting_for.type}; Ben was shown ${JSON.stringify(shown)}; card name sent to Ben: ${JSON.stringify(after).includes("Grizzly Bears")}`);
    expect(JSON.stringify(after).includes("Grizzly Bears"), "Ben was sent the card Ana picked up and put back").toBe(false);
    expect(shown, "Ben was shown the cast Ana had backed out of").toEqual([]);
  } finally {
    a.close();
    b.close();
  }
});

const basics = { main: copies([12, "Forest"], [12, "Island"], [12, "Mountain"], [12, "Plains"], [12, "Swamp"]) };

test("a takeback never hands a player back the seven they mulliganed away", async () => {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben");
  try {
    await a.host(basics, { code, sandbox: false });
    await b.join(code, basics);
    await a.until("the game", () => a.state !== null);
    await a.until("the play/draw choice or the opening", () => a.state?.waiting_for.type !== "ChooseStartingPlayer" || a.waitingSeat() !== null);
    if (a.state?.waiting_for.type === "ChooseStartingPlayer") await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
    const handOf = (s: ProtocolSeat) => s.state!.players[s.player].hand.map((id) => s.state!.objects[String(id)].name).sort().join(",");
    const idsOf = (s: ProtocolSeat) => s.state!.players[s.player].hand.slice().sort((x, y) => x - y).join(",");

    // Ben keeps. Ana mulligans, sees a new seven, bottoms one and keeps six.
    await b.play(KEEP);
    await a.until("Ben's keep", () => a.revision >= b.revision);
    const firstSeven = { names: handOf(a), ids: idsOf(a) };
    await a.play({ type: "MulliganDecision", data: { choice: { type: "Mulligan" } } });
    await a.until("the new seven", () => idsOf(a) !== firstSeven.ids && a.state!.players[a.player].hand.length === 7);
    const secondSeven = { names: handOf(a), ids: idsOf(a) };
    await a.play(KEEP);
    const bottoming = () => JSON.stringify(a.state?.waiting_for).includes("BottomCards");
    await a.until("the card to bottom", bottoming);
    const bottom = a.legal.find((x) => x.type === "SelectCards") ?? { type: "SelectCards", data: { cards: [a.state!.players[a.player].hand[0]] } };
    await a.play(bottom).catch((error: unknown) => { throw new Error(`bottoming refused: ${String(error)}; legal ${JSON.stringify(a.legal).slice(0, 400)}`); });
    await a.until("the first turn", () => a.state?.waiting_for.type === "Priority");
    await settle(a, b);

    // Turn 1 as two browsers play it: passes at the stops, Ana's land, then Ben asks to take back, twice.
    await passUntil(a, b, "Ana's land drop", () => a.mine() && landPlay(a) !== undefined);
    await a.play(landPlay(a)!);
    await settle(a, b);
    let approved = 0;
    for (; approved < 4 && a.state?.waiting_for.type !== "MulliganDecision"; approved++) {
      try {
        await takeback(b, a);
      } catch {
        break;
      }
    }
    console.log(`mulligan: ${approved} takebacks approved; now ${a.state!.waiting_for.type}; Ana's hand is ${a.state!.players[a.player].hand.length} cards, the first seven again: ${idsOf(a) === firstSeven.ids}`);
    const heldAgain = idsOf(a) === firstSeven.ids;
    if (heldAgain && a.state?.waiting_for.type === "MulliganDecision") {
      // What it is worth: taking the mulligan again gives the cards already seen.
      await a.play({ type: "MulliganDecision", data: { choice: { type: "Mulligan" } } });
      await a.until("the mulligan again", () => idsOf(a) !== firstSeven.ids);
      console.log(`mulligan: taking it again gives the same seven: ${idsOf(a) === secondSeven.ids}`);
    }
    expect(heldAgain, `Ana held the seven she mulliganed away (${firstSeven.names}) after seeing what the mulligan gives (${secondSeven.names})`).toBe(false);
  } finally {
    a.close();
    b.close();
  }
});

const bo3Deck = { main: copies([60, "Forest"]), sideboard: copies([15, "Forest"]) };

test("between games, a takeback still needs the other player's yes", async () => {
  const code = nextCode();
  const a = await ProtocolSeat.connect(server.url, "Ana");
  const b = await ProtocolSeat.connect(server.url, "Ben");
  try {
    await a.host(bo3Deck, { code, sandbox: false, match: "Bo3" });
    await b.join(code, bo3Deck);
    await a.until("the game", () => a.state !== null);
    await a.until("the play/draw choice or the opening", () => a.state?.waiting_for.type !== "ChooseStartingPlayer" || a.waitingSeat() !== null);
    if (a.state?.waiting_for.type === "ChooseStartingPlayer") await (a.mine() ? a : b).play({ type: "ChooseStartingPlayer", data: { player: a.player } });
    for (const s of [a, b]) await s.until("the mulligan step", () => s.state?.waiting_for.type === "MulliganDecision");
    await b.play(KEEP);
    await a.until("Ben's keep", () => a.revision >= b.revision);
    await a.play(KEEP);
    await a.until("the first turn", () => a.state?.waiting_for.type !== "MulliganDecision");

    // Ana concedes game 1: sideboarding for game 2.
    await a.play({ type: "Concede", data: { player_id: a.player } });
    for (const s of [a, b]) await s.until("sideboarding", () => s.state?.waiting_for.type === "BetweenGamesSideboard");
    const submit = (s: ProtocolSeat) => s.legal.find((x) => x.type === "SubmitSideboard");
    await b.until("Ben's sideboard choice", () => submit(b) !== undefined);
    await b.play(submit(b)!);
    await settle(a, b);
    await a.until("Ana's sideboard choice", () => submit(a) !== undefined);
    await a.play(submit(a)!);
    // Both have submitted: Ana, who lost, is asked who plays first.
    for (const s of [a, b]) await s.until("the play/draw choice", () => s.state?.waiting_for.type === "BetweenGamesChoosePlayDraw");

    // Ben asks to take back his submission. Ana has to be asked: it undoes hers too.
    const refused = b.rejected.length;
    const resolved = count(b, "TakebackResolved");
    b.send({ type: "RequestTakeback" });
    await b.until("the request's fate", () => count(a, "TakebackRequested") > 0 || count(b, "TakebackResolved") > resolved || b.rejected.length > refused);
    await settle(a, b);
    console.log(`between games: Ana asked ${count(a, "TakebackRequested")} times; Ben's notices ${count(b, "TakebackResolved") - resolved}; now ${a.state!.waiting_for.type}`);
    expect(count(b, "TakebackResolved") - resolved, "the takeback was approved with nobody asked").toBe(0);
    expect(a.state!.waiting_for.type, "Ana's submitted sideboard was undone without her yes").toBe("BetweenGamesChoosePlayDraw");
  } finally {
    a.close();
    b.close();
  }
});
