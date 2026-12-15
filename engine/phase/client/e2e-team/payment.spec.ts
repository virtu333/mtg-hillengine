import { test } from "@playwright/test";

import { cardShowing, closeTable, create, expect, mainButton, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

// Team players pay for spells by hand by default (Dave, 2026-12-15): casting
// opens the payment panel, the player taps lands on the table, and Pay taps
// whatever is still owed.
const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The browser seat in its own main phase with three Forests out and Grizzly Bears in hand; the Bears picked up and cast. */
async function castBears(t: Table): Promise<number[]> {
  const { host, guest } = t;
  const page = guest.page;
  await setPhase(t, "PreCombatMain", t.me);
  const forests = await create(t, "Forest", t.me, "Battlefield", 3);
  await create(t, "Grizzly Bears", t.me, "Hand");
  await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
  const bears = page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" });
  await expect(bears).toBeVisible();
  await page.waitForTimeout(500);
  await bears.click();
  const cast = mainButton(page, "Cast Grizzly Bears");
  await expect(cast).toBeVisible();
  await page.waitForTimeout(500);
  await cast.click();
  return forests;
}

test.describe("paying for a spell by hand", () => {
  test("a land tapped on the table pays, and Pay taps the rest", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const forests = await castBears(t);
      const pay = page.getByRole("button", { name: "Pay", exact: true });
      await expect(pay).toBeVisible();
      expect(forests.filter((id) => host.state!.objects[String(id)]?.tapped)).toEqual([]);

      await cardShowing(page, forests[2]).click();
      await host.until("the Forest tapped by hand", () => host.state!.objects[String(forests[2])]?.tapped === true);
      await page.waitForTimeout(300);
      await pay.click();
      await host.until("Grizzly Bears on the stack", () => host.objectsNamed("Grizzly Bears", "Stack").length === 1);
      const tapped = forests.filter((id) => host.state!.objects[String(id)]?.tapped);
      expect(tapped).toHaveLength(2);
      expect(tapped).toContain(forests[2]);
    } finally {
      await closeTable(t);
    }
  });

  test("Cancel puts the spell back in hand with the lands untapped", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const forests = await castBears(t);
      const cancel = page.getByRole("button", { name: "Cancel", exact: true });
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      await cancel.click();
      await expect(page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" })).toBeVisible();
      await host.until("the cast withdrawn", () => host.state!.stack.length === 0 && host.waitingSeat() === t.me);
      expect(host.objectsNamed("Grizzly Bears", "Stack")).toEqual([]);
      expect(forests.filter((id) => host.state!.objects[String(id)]?.tapped)).toEqual([]);
    } finally {
      await closeTable(t);
    }
  });
});
