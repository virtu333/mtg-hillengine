import { test } from "@playwright/test";

import { browserPassesUntil, closeTable, create, expect, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Wish (CR 400.11b): "You may play a card you own from outside the game this
 * turn." The sideboard card is picked when it is played, not when Wish
 * resolves: resolving it leaves a "Play from Sideboard" button, and the
 * picked card is cast from hand right away.
 */

const deck = { main: copies([60, "Wish"]), sideboard: copies([1, "Opt"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("Wish: the sideboard card is picked when it is played", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck, { hostDeck: { main: copies([60, "Mountain"]) } });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    await create(t, "Mountain", t.me, "Battlefield", 3);
    await create(t, "Island", t.me, "Battlefield", 1);
    const hand = page.locator(`[data-motion-anchor="hand:${t.me}"]`);

    await hand.getByRole("button", { name: "Wish", exact: true }).first().dblclick();
    await host.until("Wish on the stack", () => host.state!.stack.length === 1);
    const wishResolved = () =>
      host.state!.stack.length === 0 && host.objectsNamed("Wish", "Graveyard").length === 1;
    await browserPassesUntil(t, "Wish to resolve", wishResolved);

    // Nothing was chosen at resolution: no card came in from the sideboard.
    expect(host.objectsNamed("Opt")).toHaveLength(0);
    const playFromSideboard = page.getByRole("button", { name: "Play from Sideboard" });
    await expect(playFromSideboard).toBeVisible();
    await page.screenshot({ path: test.info().outputPath("wish-button.png") });

    await playFromSideboard.click();
    await expect(page.getByText("Play From Sideboard")).toBeVisible();
    await page.screenshot({ path: test.info().outputPath("wish-pick.png") });
    await page.getByRole("button", { name: /^Opt/ }).click();
    await page.getByRole("button", { name: "Confirm" }).click();

    const opt = hand.getByRole("button", { name: "Opt", exact: true });
    await expect(opt).toBeVisible();
    await opt.dblclick();
    await host.until("Opt on the stack", () => host.objectsNamed("Opt", "Stack").length === 1);
    await browserPassesUntil(t, "Opt to resolve", () => host.objectsNamed("Opt", "Graveyard").length === 1);
    await expect(playFromSideboard).toHaveCount(0);
  } finally {
    await closeTable(t);
  }
});
