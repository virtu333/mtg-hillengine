import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, castFromHand, closeTable, create, expect, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Samwise Gamgee, Cauldron Familiar and a free sacrifice outlet: each time
 * round the loop Ana loses 1 life. In a Modern game Ben goes round once and
 * the engine offers to repeat it; in a Standard one, where loop shortcuts are
 * off, he keeps clicking and nothing gets in his way.
 */

let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const deck = { main: copies([60, "Swamp"]) };

const inPlay = (t: Table, name: string) => t.host.objectsNamed(name, "Battlefield");
const life = (t: Table, player: number) => t.host.state!.players[player].life;
const waiting = (t: Table) => t.host.state!.waiting_for.type;
const settled = (t: Table) => waiting(t) === "Priority" && t.host.state!.stack.length === 0 && t.host.waitingSeat() === t.me;

/** Ben's main phase with all three out, the Familiar's first drain done and one Food made. */
async function loopReady(t: Table): Promise<void> {
  await setPhase(t, "PreCombatMain", t.me);
  await create(t, "Samwise Gamgee", t.me, "Battlefield");
  await create(t, "Viscera Seer", t.me, "Battlefield");
  await create(t, "Cauldron Familiar", t.me, "Battlefield", 1, true);
  await orderTriggers(t);
  await browserPassesUntil(t, "the first Food", () => settled(t) && inPlay(t, "Food").length === 1);
  expect(life(t, t.host.player)).toBe(19);
}

/** The Familiar's and Samwise's triggers, in the order offered. */
async function orderTriggers(t: Table): Promise<void> {
  await t.host.until("the trigger order", () => waiting(t) === "OrderTriggers");
  const order = t.guest.page.getByRole("dialog", { name: "Order your triggers" });
  await expect(order).toBeVisible();
  await t.guest.page.waitForTimeout(500);
  await order.getByRole("button", { name: "Confirm" }).click();
  await t.host.until("the triggers on the stack", () => waiting(t) !== "OrderTriggers");
}

/** Ben picks `id` on the board for a sacrifice cost and pays it. */
async function sacrifice(t: Table, id: number): Promise<void> {
  const page = t.guest.page;
  await expect(page.getByRole("button", { name: "Sacrifice (0/1)" })).toBeVisible();
  await page.waitForTimeout(500);
  await cardShowing(page, id).click();
  await page.getByRole("button", { name: "Sacrifice (1/1)" }).click();
}

/** Once round: the Seer eats the Familiar, the Food brings it back, its triggers go on the stack. */
async function onceRound(t: Table): Promise<void> {
  const { host, guest } = t;
  const page = guest.page;
  await page.waitForTimeout(500);
  await cardShowing(page, inPlay(t, "Viscera Seer")[0].id).click();
  await sacrifice(t, inPlay(t, "Cauldron Familiar")[0].id);
  await host.until("the Familiar in the graveyard", () => inPlay(t, "Cauldron Familiar").length === 0);
  await browserPassesUntil(t, "the scry", () => waiting(t) === "ScryChoice");
  const done = page.getByRole("dialog").getByRole("button", { name: "Done" });
  await expect(done).toBeVisible();
  await page.waitForTimeout(500);
  await done.click();
  await host.until("the scry done", () => settled(t));
  // It can come back from the graveyard, so it is shown at the end of the hand too.
  const familiar = page.locator(".tt-hand").getByRole("button", { name: /Cauldron Familiar/ });
  await expect(familiar).toBeVisible();
  await page.waitForTimeout(500);
  await familiar.dblclick();
  await sacrifice(t, inPlay(t, "Food")[0].id);
  await browserPassesUntil(t, "the Familiar back", () => waiting(t) === "OrderTriggers");
  await orderTriggers(t);
}

/** Ben takes the offered shortcut `times` times, and Ana, who may say where it stops, lets it run. */
async function takeShortcut(t: Table, times: number): Promise<void> {
  const { host, guest } = t;
  await browserPassesUntil(t, "the shortcut offer", () => waiting(t) === "LoopShortcut");
  const offer = guest.page.getByRole("dialog", { name: "Loop Shortcut" });
  await expect(offer).toBeVisible();
  await guest.page.waitForTimeout(500);
  await offer.getByRole("textbox").or(offer.getByRole("spinbutton")).fill(String(times));
  await expect(offer).toContainText(`-${times} life — Ana`);
  await expect(offer).toContainText(`${times} life — Ben`);
  await offer.getByRole("button", { name: "Take the shortcut" }).click();
  await host.until("Ana's answer", () => waiting(t) === "RespondToShortcut" && host.mine());
  await host.play({ type: "RespondToShortcut", data: { response: "Accept" } });
}

test("a loop played by hand keeps working round after round", async ({ browser }) => {
  test.setTimeout(120_000);
  const t = await sandboxGame(browser, server, deck);
  try {
    await loopReady(t);
    for (let round = 1; round <= 4; round++) {
      await onceRound(t);
      await browserPassesUntil(t, `round ${round} done`, () => settled(t) && inPlay(t, "Food").length === 1);
      expect(life(t, t.host.player)).toBe(19 - round);
      expect(life(t, t.me)).toBe(21 + round);
    }
  } finally {
    await closeTable(t);
  }
});

test("in a Modern game the loop is played once, then repeated as often as Ben says", async ({ browser }) => {
  test.setTimeout(120_000);
  const t = await sandboxGame(browser, server, deck, { format: "Modern" });
  try {
    const { host } = t;
    await loopReady(t);
    // Five more times, and Ben still has the turn and the pieces.
    await onceRound(t);
    await takeShortcut(t, 5);
    await browserPassesUntil(t, "five rounds later", () => settled(t) && inPlay(t, "Food").length === 1);
    expect(life(t, host.player)).toBe(13);
    expect(life(t, t.me)).toBe(27);
    expect(inPlay(t, "Cauldron Familiar")).toHaveLength(1);

    // Offered again on the next round, and this time he goes all the way.
    await onceRound(t);
    await takeShortcut(t, 12);
    await host.until("the end of the game", () => waiting(t) === "GameOver");
    expect((host.state!.waiting_for.data as { winner: number }).winner).toBe(t.me);
  } finally {
    await closeTable(t);
  }
});

test("Ben stops Ana's loop after three rounds, with a play to make", async ({ browser }) => {
  test.setTimeout(120_000);
  const t = await sandboxGame(browser, server, deck, { format: "Modern" });
  try {
    const { host, guest } = t;
    await setPhase(t, "PreCombatMain", host.player);
    await create(t, "Mountain", t.me, "Battlefield");
    await create(t, "Lightning Bolt", t.me, "Hand");
    await create(t, "Samwise Gamgee", host.player, "Battlefield");
    const [seer] = await create(t, "Viscera Seer", host.player, "Battlefield");
    const [familiar] = await create(t, "Cauldron Familiar", host.player, "Battlefield", 1, true);

    /** Wait for Ana's prompt, then give the first answer the engine offers that fits. */
    const answer = async (type: string, fits: (data: Record<string, unknown>) => boolean = () => true) => {
      const offered = () => host.legal.find((a) => a.type === type && fits(a.data as Record<string, unknown>));
      await host.until(`Ana's ${type}`, () => host.mine() && offered() !== undefined);
      await host.play(offered()!);
    };
    const activate = (source: number) => answer("ActivateAbility", (d) => d.source_id === source);
    const pick = (card: number) => answer("SelectCards", (d) => (d.cards as number[])[0] === card);
    const anasMove = () => waiting(t) === "Priority" && host.state!.stack.length === 0 && host.mine();

    // Ana's first drain, then once round by hand.
    await answer("OrderTriggers");
    await browserPassesUntil(t, "Ana's first Food", anasMove);
    await activate(seer);
    await pick(familiar);
    await browserPassesUntil(t, "Ana's scry", () => waiting(t) === "ScryChoice");
    await answer("SelectCards", (d) => (d.cards as number[]).length === 1);
    await activate(familiar);
    await pick(inPlay(t, "Food")[0].id);
    await browserPassesUntil(t, "Ana's triggers", () => waiting(t) === "OrderTriggers");
    await answer("OrderTriggers");
    await browserPassesUntil(t, "Ana's shortcut offer", () => waiting(t) === "LoopShortcut");
    expect(life(t, t.me)).toBe(18);
    await host.play({ type: "DeclareShortcut", data: { count: { Fixed: 10 }, template: null } });

    const proposal = guest.page.getByRole("dialog", { name: "Loop Shortcut Proposed" });
    await expect(proposal).toContainText("Repeat at most 10 times.");
    await guest.page.waitForTimeout(500);
    await proposal.getByRole("spinbutton").fill("3");
    await proposal.getByRole("button", { name: "Shorten it" }).click();
    await host.until("Ben's chance to act", () => waiting(t) === "Priority" && host.waitingSeat() === t.me);
    expect(life(t, t.me)).toBe(15);
    expect(life(t, host.player)).toBe(25);
    await expect(proposal).toBeHidden();
    // He can cast the Bolt there.
    await guest.page.waitForTimeout(500);
    await castFromHand(guest.page, "Lightning Bolt");
    await expect(guest.page.getByRole("button", { name: "Choose: Ana" })).toBeVisible();
  } finally {
    await closeTable(t);
  }
});
