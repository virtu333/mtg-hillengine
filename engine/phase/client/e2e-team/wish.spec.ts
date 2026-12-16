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
    // Six Mountains: three for Wish, three so a second Wish can be picked up.
    await create(t, "Mountain", t.me, "Battlefield", 6);
    await create(t, "Island", t.me, "Battlefield", 1);
    const hand = page.locator(`[data-motion-anchor="hand:${t.me}"]`);
    // Let the new lands settle: the table refuses clicks while cards move.
    await page.waitForTimeout(1_000);

    // Team players pay by hand: the payment panel opens, and Pay taps what the spell owes.
    const pay = page.getByRole("button", { name: "Pay", exact: true });
    await hand.getByRole("button", { name: "Wish", exact: true }).first().dblclick();
    await pay.click();
    await host.until("Wish on the stack", () => host.state!.stack.length === 1 && host.state!.waiting_for.type !== "ManaPayment");
    const wishResolved = () =>
      host.state!.stack.length === 0 && host.objectsNamed("Wish", "Graveyard").length === 1;
    await browserPassesUntil(t, "Wish to resolve", wishResolved);

    // Nothing was chosen at resolution: no card came in from the sideboard.
    expect(host.objectsNamed("Opt")).toHaveLength(0);
    const playFromSideboard = page.getByRole("button", { name: "Play from Sideboard", exact: true });
    await expect(playFromSideboard).toBeVisible();
    await page.screenshot({ path: test.info().outputPath("wish-button.png") });

    // Review finding: the unused permission lasts the turn, so picking up
    // another card still offers Cast and Put back beside it.
    await hand.getByRole("button", { name: "Wish", exact: true }).first().click();
    await expect(page.getByRole("button", { name: "Cast Wish", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Put back", exact: true })).toBeVisible();
    await expect(playFromSideboard).toBeVisible();
    await page.screenshot({ path: test.info().outputPath("wish-button-lifted.png") });
    await page.getByRole("button", { name: "Put back", exact: true }).click();
    await expect(page.getByRole("button", { name: "Put back", exact: true })).toHaveCount(0);

    await playFromSideboard.click();
    await expect(page.getByText("Play From Sideboard", { exact: true })).toBeVisible();
    // Only so the saved screenshot shows the dialog after its fade-in.
    await page.waitForTimeout(500);
    await page.screenshot({ path: test.info().outputPath("wish-pick.png") });
    await page.getByRole("button", { name: /^Opt/ }).click();
    await page.getByRole("button", { name: "Confirm" }).click();

    const opt = hand.getByRole("button", { name: "Opt", exact: true });
    await expect(opt).toBeVisible();
    // The table refuses clicks on a card that has just moved (here, into the
    // hand), so wait out its settle time the way a player's eye would.
    await page.waitForTimeout(1_000);
    await opt.dblclick();
    await pay.click();
    // The picked card is cast from hand like any other card.
    await host.until("Opt on the stack", () => host.objectsNamed("Opt", "Stack").length === 1 && host.state!.waiting_for.type !== "ManaPayment");
    await expect(playFromSideboard).toHaveCount(0);
  } finally {
    await closeTable(t);
  }
});
