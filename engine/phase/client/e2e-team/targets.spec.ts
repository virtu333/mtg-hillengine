import { test } from "@playwright/test";

import { browserPassesUntil, closeTable, create, expect, mainButton, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test.describe("choosing a target in a graveyard", () => {
  test("the graveyard window that opened for the choice closes once the target is picked", async ({ browser }) => {
    // Team launch smoke test, 2026-12-15: after picking Raise Dead's target
    // the graveyard window stayed open, its backdrop over the main button, and
    // the picked card's hover preview stayed on screen.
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

      const raiseDead = page.locator(".tt-hand").getByRole("button", { name: "Raise Dead" });
      await expect(raiseDead).toBeVisible();
      await page.waitForTimeout(500);
      await raiseDead.click();
      const cast = mainButton(page, "Cast Raise Dead");
      await expect(cast).toBeVisible();
      await page.waitForTimeout(500);
      await cast.click();

      // The graveyard opens by itself for the choice.
      const inWindow = (id: number) => page.getByRole("dialog").locator(`[data-object-id="${id}"]`);
      const pick = inWindow(bears[0]);
      await expect(pick).toBeVisible();
      await pick.hover();
      await expect(page.locator("[data-card-preview]").first()).toBeVisible();
      await pick.click();
      await host.until("the target chosen", () => host.state!.waiting_for.type !== "TargetSelection");

      await expect(inWindow(bears[1])).toHaveCount(0);
      await page.mouse.move(5, 5);
      await expect(page.locator("[data-card-preview]").first()).toBeHidden();

      // Paying by hand (the team default): Pay sits under where the window's backdrop was.
      await page.getByRole("button", { name: "Pay", exact: true }).click({ timeout: 5_000 });
      await host.until("Raise Dead on the stack", () => host.objectsNamed("Raise Dead", "Stack").length === 1);
      await browserPassesUntil(t, "Raise Dead resolved", () => host.state!.stack.length === 0 && host.waitingSeat() === t.me);
      expect(host.objectsNamed("Grizzly Bears", "Graveyard").map((o) => o.id)).toEqual([bears[1]]);

      // The main button takes a click: nothing covers it.
      const main = page.getByRole("button", { name: "More ways to pass" }).locator("xpath=preceding-sibling::button[1]");
      await main.click({ timeout: 5_000 });
      await host.until("the turn moved past the main phase", () => host.state!.phase !== "PreCombatMain");
    } finally {
      await closeTable(t);
    }
  });
});
