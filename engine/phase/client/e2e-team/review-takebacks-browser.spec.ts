import { test } from "@playwright/test";

import { choosePlayFirst, closeTable, create, expect, guestKeeps, mainButton, openTable, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies, type GameAction } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";
import { FakeWorkspace } from "./harness/workspace";

/*
 * Whole-table review 2026-12-18, takebacks, as a player's browser has them:
 * Ben is the browser seat, Ana a protocol seat that answers his requests.
 *
 * Each test asserts the behaviour a player should get. They failed on
 * 749cb7f0 and pass with the fixes (TB-01, TB-03, TB-04, TB-05).
 */

const KEEP: GameAction = { type: "MulliganDecision", data: { choice: { type: "Keep" } } };
const basics = { main: copies([12, "Forest"], [12, "Island"], [12, "Mountain"], [12, "Plains"], [12, "Swamp"]) };
const forests = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

function count(t: Table, type: string): number {
  return t.host.seen.filter((seen) => seen === type).length;
}

/** Ben clicks "Ask for a takeback" and Ana says yes. */
async function benTakesBack(t: Table): Promise<void> {
  const { host, guest } = t;
  const asked = count(t, "TakebackRequested");
  const resolved = count(t, "TakebackResolved");
  const takeBack = guest.page.getByRole("button", { name: /Ask for a takeback/ });
  await expect(takeBack).toBeVisible();
  await takeBack.click();
  await host.until("Ben's takeback request", () => count(t, "TakebackRequested") > asked);
  host.send({ type: "RespondTakeback", data: { approve: true } });
  await host.until("the takeback approved", () => count(t, "TakebackResolved") > resolved);
}

test("a takeback never undoes a kept opening hand", async ({ browser }) => {
  const workspace = new FakeWorkspace();
  const t = await openTable(browser, server, { hostDeck: basics, guestDeck: basics, match: "Bo1", workspace });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await choosePlayFirst(t, false);
    // Ben keeps seven, then Ana keeps: turn 1, Ana's upkeep. (Ana can't see
    // Ben's keep while she is still deciding.)
    await guestKeeps(t);
    await host.play(KEEP);
    await host.until("the first turn", () => host.state?.waiting_for.type !== "MulliganDecision");
    await expect.poll(() => workspace.openingHands.length, { timeout: 10_000 }).toBeGreaterThan(0);
    expect(workspace.openingHands.at(-1)).toMatchObject({ game: 1, bottom: [] });

    // "I meant to mulligan": Ben asks to take back. Keeping a hand is not a
    // play: the request is refused, and Ana is never asked.
    const takeBack = page.getByRole("button", { name: /Ask for a takeback/ });
    await expect(takeBack).toBeVisible();
    await page.waitForTimeout(600);
    await takeBack.click();
    await page.waitForTimeout(1_500);
    expect(count(t, "TakebackRequested"), "Ana was asked to undo Ben's kept hand").toBe(0);
    expect(host.state!.waiting_for.type).not.toBe("MulliganDecision");
    expect(host.state!.turn_number).toBe(1);
    expect(host.state!.players[t.me].hand.length, "Ben plays this game with the seven he kept").toBe(7);
  } finally {
    await closeTable(t);
  }
});

/** Ben's lands on the battlefield, as Ana's seat has them. */
function bensLands(t: Table): number {
  const state = t.host.state!;
  return state.battlefield.map((id) => state.objects[String(id)]).filter((o) => o?.controller === t.me).length;
}

/**
 * Ben in his main phase with three Forests out and Grizzly Bears in hand, the
 * Bears picked up and cast: he is paying. With `landFirst` he plays a Forest
 * from his hand before he picks the Bears up.
 */
async function benStartsBears(t: Table, opts: { landFirst?: boolean } = {}): Promise<void> {
  const { host, guest } = t;
  const page = guest.page;
  await setPhase(t, "PreCombatMain", t.me);
  await create(t, "Forest", t.me, "Battlefield", 3);
  await create(t, "Grizzly Bears", t.me, "Hand");
  await host.until("Ben's priority", () => host.waitingSeat() === t.me);
  // The new card slides the hand over, and the table drops a click on a card that
  // just moved: count the waits below from when Ben's own table shows it.
  const bears = page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" });
  await expect(bears).toBeVisible();
  if (opts.landFirst) {
    await page.waitForTimeout(900);
    await page.locator(".tt-hand").getByRole("button", { name: "Forest" }).first().click();
    const play = page.getByRole("button", { name: /^Play Forest/ });
    await expect(play).toBeVisible();
    await page.waitForTimeout(500);
    await play.click();
    await host.until("Ben's land", () => bensLands(t) === 4);
    await host.until("Ben's priority after the land", () => host.waitingSeat() === t.me && host.state?.waiting_for.type === "Priority");
  }
  await expect(bears).toBeVisible();
  await page.waitForTimeout(500);
  await bears.click();
  const cast = mainButton(page, "Cast Grizzly Bears");
  await expect(cast).toBeVisible();
  await page.waitForTimeout(500);
  await cast.click();
  await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
}

/** What Ana's view shows of a play of Ben's she should not have been shown. */
function shownToAna(t: Table, handSize: number): string[] {
  const state = t.host.state!;
  const shown: string[] = [];
  if (state.stack.length > 0) shown.push(`a stack of ${state.stack.length}`);
  if (state.players[t.me].hand.length !== handSize) shown.push(`Ben's hand at ${state.players[t.me].hand.length}`);
  if (state.waiting_for.type !== "Priority") shown.push(`waiting for ${state.waiting_for.type}`);
  if ((state as { pending_cast?: unknown }).pending_cast) shown.push(`a pending cast ${JSON.stringify((state as { pending_cast?: { cost?: unknown } }).pending_cast?.cost)}`);
  return shown;
}

test("no Take back while paying for a spell the opponent has not been shown", async ({ browser }) => {
  const t = await sandboxGame(browser, server, forests);
  try {
    const { host, guest } = t;
    await benStartsBears(t);
    expect(host.state!.stack.length, "reach guard: Ana is shown nothing of the cast").toBe(0);
    const takeBack = guest.page.getByRole("button", { name: /Ask for a takeback/ });
    const offered = await takeBack.isVisible();
    if (offered) {
      await takeBack.click();
      await host.until("the request", () => count(t, "TakebackRequested") > 0, 5_000).catch(() => undefined);
    }
    console.log(`mid-payment: Take back offered ${offered}; Ana asked ${count(t, "TakebackRequested")} time(s); her stack ${host.state!.stack.length}`);
    expect(count(t, "TakebackRequested"), "Ana was asked to approve a takeback while she is shown no play").toBe(0);
  } finally {
    await closeTable(t);
  }
});

test("a spell picked up and put back stays unseen when its caster then takes back", async ({ browser }) => {
  const t = await sandboxGame(browser, server, forests);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await benStartsBears(t, { landFirst: true });
    // Ben changes his mind: Esc puts the Bears back. Ana was shown none of it.
    await page.keyboard.press("Escape");
    await expect(page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Pay", exact: true })).toHaveCount(0);
    await host.until("Ben's priority again", () => host.waitingSeat() === t.me && host.state?.waiting_for.type === "Priority");
    const handSize = host.state!.players[t.me].hand.length;
    expect(shownToAna(t, handSize), "reach guard: Ana has been shown nothing").toEqual([]);

    // Ben presses Take back and Ana says yes. The play he backed out of is
    // not his last action: the takeback returns the Forest he played before it.
    await page.waitForTimeout(900);
    await benTakesBack(t);
    await page.waitForTimeout(1_000);
    expect(bensLands(t), "the takeback returned the Forest").toBe(3);
    const shown = shownToAna(t, handSize + 1);
    console.log(`cancel then Take back: Ana is shown ${JSON.stringify(shown)}; Ben's table shows Pay: ${await page.getByRole("button", { name: "Pay", exact: true }).isVisible()}`);
    expect(shown, "Ana was shown the cast Ben had backed out of").toEqual([]);
  } finally {
    await closeTable(t);
  }
});

/** Where the game stands, as Ana's seat has it. */
function where(t: Table): string {
  const state = t.host.state!;
  return `turn ${state.turn_number} ${state.phase}, waiting on ${t.host.waitingSeat() === t.me ? "Ben" : "Ana"}`;
}

test("a takeback of a pass the table made by itself gives the window back to the player", async ({ browser }) => {
  const t = await sandboxGame(browser, server, forests);
  try {
    const { host, guest } = t;
    const page = guest.page;
    // Ana's main phase. She passes; Ben has no stop there, so his table passes for him: on to her combat.
    await setPhase(t, "PreCombatMain", host.player);
    await host.until("Ana's priority", () => host.mine());
    await page.waitForTimeout(1_200);
    await host.play({ type: "PassPriority" });
    await host.until("Ben's automatic pass", () => host.mine() && host.state?.phase !== "PreCombatMain", 15_000);
    await page.waitForTimeout(1_000);

    // "Wait, I had a response": Ben asks for that pass back and Ana says yes.
    await benTakesBack(t);
    expect(host.state!.phase, "reach guard: the takeback restored Ana's main phase").toBe("PreCombatMain");
    expect(host.waitingSeat(), "reach guard: with Ben to act").toBe(t.me);
    const restored = where(t);
    await page.waitForTimeout(3_000);
    console.log(`automatic pass: restored to ${restored}; 3 s later ${where(t)}; Ben's button reads "${await page.locator("[data-main-button]").innerText()}"`);
    expect(where(t), "Ben's table passed the window the takeback had just given back").toBe(restored);
  } finally {
    await closeTable(t);
  }
});

test("Take back brings back a land played before passing to combat", async ({ browser }) => {
  const t = await sandboxGame(browser, server, forests);
  let running = true;
  try {
    const { host, guest } = t;
    const page = guest.page;
    const lands = () => host.state!.battlefield.map((id) => host.state!.objects[String(id)]).filter((o) => o?.controller === t.me).length;
    await setPhase(t, "PreCombatMain", t.me);
    await host.until("Ben's priority", () => host.waitingSeat() === t.me);
    // Ana's side as her table plays it: no stop in Ben's main phases (it passes), a stop at his beginning of combat (it waits).
    const ana = (async () => {
      while (running) {
        const inBensMain = () => host.mine() && host.state?.waiting_for.type === "Priority" && host.state.active_player === t.me && /Main/.test(String(host.state.phase));
        if (inBensMain()) {
          await new Promise((r) => setTimeout(r, 250));
          if (running && inBensMain()) await host.play({ type: "PassPriority" }).catch(() => undefined);
        }
        await new Promise((r) => setTimeout(r, 50));
      }
    })();
    try {
      // Ben plays a land and passes to combat. His table passes his own beginning of combat (no stop); Ana's waits there.
      await page.waitForTimeout(900);
      await page.locator(".tt-hand").getByRole("button", { name: "Forest" }).first().click();
      const play = page.getByRole("button", { name: /^Play Forest/ });
      await expect(play).toBeVisible();
      await page.waitForTimeout(500);
      await play.click();
      await host.until("Ben's land", () => lands() === 1);
      await page.waitForTimeout(900);
      await page.locator("[data-main-button]").click();
      await host.until("the game at rest with Ana in Ben's combat", () => host.mine() && !/Main/.test(String(host.state?.phase)), 15_000);
      await page.waitForTimeout(1_500);
      const rest = where(t);

      // Ben wants the land back. Three presses would do it: the automatic pass, his own pass, the land.
      const trail: string[] = [];
      let asks = 0;
      for (; asks < 5 && lands() === 1; asks++) {
        await benTakesBack(t);
        const restored = where(t);
        await page.waitForTimeout(3_000);
        trail.push(`${restored} -> ${where(t)}`);
      }
      console.log(`land then combat: at rest ${rest}; ${asks} takebacks approved, each "restored -> 3 s later": ${trail.join(" | ")}; lands out ${lands()}`);
      expect(lands(), `the land is still out after ${asks} approved takebacks`).toBe(0);
    } finally {
      running = false;
      await ana;
    }
  } finally {
    running = false;
    await closeTable(t);
  }
});
