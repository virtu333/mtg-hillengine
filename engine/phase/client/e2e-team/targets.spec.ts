import { test, type Page } from "@playwright/test";

import { browserPassesUntil, closeTable, create, expect, hostCasts, mainButton, pressPay, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The browser seat picks `name` up from its hand and casts it with the main button. */
async function castFromHand(page: Page, name: string): Promise<void> {
  const card = page.locator(".tt-hand").getByRole("button", { name });
  await expect(card).toBeVisible();
  await page.waitForTimeout(500);
  await card.click();
  const cast = mainButton(page, `Cast ${name}`);
  await expect(cast).toBeVisible();
  await page.waitForTimeout(500);
  await cast.click();
}

/** Object `id` shown in an open window (the graveyard viewer is a dialog). */
function inWindow(page: Page, id: number) {
  return page.getByRole("dialog").locator(`[data-object-id="${id}"]`);
}

/** After the target is picked: Pay (the team default is paying by hand) and let the spell resolve. */
async function payAndResolve(t: Table, name: string): Promise<void> {
  const { host, guest } = t;
  // Pay sits under where the window's backdrop was.
  await pressPay(guest.page);
  await host.until(`${name} on the stack`, () => host.objectsNamed(name, "Stack").length === 1);
  await browserPassesUntil(t, `${name} resolved`, () => host.state!.stack.length === 0 && host.waitingSeat() === t.me);
}

test.describe("choosing a target in a graveyard", () => {
  test("the graveyard window that opened for the choice closes once the target is picked", async ({ browser }) => {
    // Team launch smoke test, 2026-12-15: after picking Raise Dead's target
    // the graveyard window stayed open, its backdrop over the main button.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await create(t, "Swamp", t.me, "Battlefield");
      // Two creature cards, so the spell asks which one whether or not a lone target is asked for.
      const bears = await create(t, "Grizzly Bears", t.me, "Graveyard", 2);
      await create(t, "Raise Dead", t.me, "Hand");
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      await castFromHand(page, "Raise Dead");

      // The graveyard opens by itself for the choice.
      await expect(inWindow(page, bears[0])).toBeVisible();
      await inWindow(page, bears[0]).click();
      // The target is chosen: the cast moves on to paying.
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      await expect(inWindow(page, bears[1])).toHaveCount(0);

      await payAndResolve(t, "Raise Dead");
      expect(host.objectsNamed("Grizzly Bears", "Graveyard").map((o) => o.id)).toEqual([bears[1]]);

      // The main button takes a click: nothing covers it. Its prompt is new,
      // so wait out the button's settle time (BUTTON_SETTLE_MS, 400 ms) first,
      // counted from when the browser has the empty stack (it gets updates
      // after the protocol seat; Pass all shows only with an empty stack).
      await expect(page.locator("[data-pass-all]")).toBeVisible();
      await page.waitForTimeout(450);
      const main = page.getByRole("button", { name: "More ways to pass" }).locator("xpath=preceding-sibling::button[1]");
      await main.click({ timeout: 5_000 });
      await host.until("priority passed to the opponent", () => host.waitingSeat() === host.player);
    } finally {
      await closeTable(t);
    }
  });

  test("a graveyard opened from its pile during a choice closes once the target is picked", async ({ browser }) => {
    // Fresh review of the fix: with targets in both graveyards nothing opens
    // by itself; the player opens one from its glowing pile.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await create(t, "Swamp", t.me, "Battlefield");
      const [mine] = await create(t, "Grizzly Bears", t.me, "Graveyard");
      await create(t, "Grizzly Bears", host.player, "Graveyard");
      await create(t, "Cling to Dust", t.me, "Hand");
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      await castFromHand(page, "Cling to Dust");
      // Asked for a target: the browser seat's graveyard pile offers it.
      await expect(page.getByRole("button", { name: /^Your graveyard.*you can choose/ })).toBeVisible();

      await page.getByRole("button", { name: /^Your graveyard/ }).click();
      await expect(inWindow(page, mine)).toBeVisible();
      await inWindow(page, mine).click();
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      await expect(inWindow(page, mine)).toHaveCount(0);

      await payAndResolve(t, "Cling to Dust");
      expect(host.objectsNamed("Grizzly Bears", "Exile").map((o) => o.id)).toEqual([mine]);
    } finally {
      await closeTable(t);
    }
  });
});

test("a spell waiting under another on the stack can be countered from its line", async ({ browser }) => {
  // Only what resolves next is a whole card; the rest of the stack is one line
  // each. That line is the button, and it has to answer for its own spell.
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", host.player);
    await create(t, "Mountain", host.player, "Battlefield", 4);
    await create(t, "Island", t.me, "Battlefield", 2);
    const [desperate] = await create(t, "Desperate Ritual", host.player, "Hand");
    const [pyretic] = await create(t, "Pyretic Ritual", host.player, "Hand");
    await create(t, "Counterspell", t.me, "Hand");
    await hostCasts(t, desperate);
    await hostCasts(t, pyretic);
    await host.play({ type: "PassPriority" });
    await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
    await castFromHand(page, "Counterspell");

    const stack = page.getByLabel("Stack", { exact: true });
    const waiting = stack.getByRole("button", { name: "Desperate Ritual" });
    await expect(waiting).toHaveClass(/tt-srow/);
    await expect(waiting).toHaveClass(/tt-tgt/);
    await page.waitForTimeout(450);
    // On its words, not its picture: the whole line takes the click.
    await waiting.getByText("Desperate Ritual").click();
    await pressPay(page);
    await host.until("Counterspell on the stack", () => host.objectsNamed("Counterspell", "Stack").length === 1);
    // Counterspell is on top now, and says what it is aimed at.
    await expect(stack.locator(".tt-sbig .tt-sto")).toHaveText(/Desperate Ritual/);
    await browserPassesUntil(t, "Counterspell resolved", () => host.objectsNamed("Counterspell", "Graveyard").length === 1);
    expect(host.objectsNamed("Desperate Ritual", "Graveyard").map((o) => o.id)).toEqual([desperate]);
    expect(host.objectsNamed("Pyretic Ritual", "Stack").map((o) => o.id)).toEqual([pyretic]);
  } finally {
    await closeTable(t);
  }
});
