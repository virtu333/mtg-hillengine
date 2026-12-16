import { test, type Page } from "@playwright/test";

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

/** Which of `forests` are tapped, as the opponent's view has them. Mid-cast she is shown the board before the cast. */
function tappedOf(t: Table, forests: number[]): number[] {
  return forests.filter((id) => t.host.state!.objects[String(id)]?.tapped);
}

/** Which of `forests` the browser seat's own table shows tapped (a card or a pile of them). */
function tappedOnTable(page: Page, forests: number[]): Promise<number[]> {
  return page.evaluate((ids) => {
    const shown = new Set<number>();
    for (const card of Array.from(document.querySelectorAll(".tt-tapped"))) {
      const members = card.getAttribute("data-motion-members")?.split(" ") ?? [card.getAttribute("data-object-id")];
      for (const id of members) if (id && ids.includes(Number(id))) shown.add(Number(id));
    }
    return [...shown].sort((a, b) => a - b);
  }, forests);
}

/** The browser seat clicks its Forests once during the payment; its own table shows one tapped. */
async function tapOneForest(t: Table, forests: number[]): Promise<void> {
  await cardShowing(t.guest.page, forests[0]).click();
  await expect.poll(() => tappedOnTable(t.guest.page, forests)).toHaveLength(1);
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
      expect(await tappedOnTable(page, forests)).toEqual([]);

      // The three Forests sit in one pile: a click taps whichever the pile gives.
      await tapOneForest(t, forests);
      // The opponent is shown none of it until the spell is cast.
      expect(tappedOf(t, forests)).toEqual([]);
      expect(host.state!.stack).toHaveLength(0);
      await page.waitForTimeout(300);
      await pay.click();
      await host.until("Grizzly Bears on the stack", () => host.objectsNamed("Grizzly Bears", "Stack").length === 1);
      // Two Forests for {1}{G}: the one tapped by hand paid, and Pay tapped one more.
      expect(tappedOf(t, forests)).toHaveLength(2);
    } finally {
      await closeTable(t);
    }
  });

  test("Cancel puts the spell back in hand and untaps a land tapped for it", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const forests = await castBears(t);
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      await tapOneForest(t, forests);
      await page.waitForTimeout(300);
      await page.getByRole("button", { name: "Cancel", exact: true }).click();
      await expect(page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" })).toBeVisible();
      await expect.poll(() => tappedOnTable(page, forests)).toEqual([]);
      // Ana then plays a card of her own, so her view is past the cancel: the real board, untapped.
      await create(t, "Grizzly Bears", host.player, "Battlefield");
      await host.until("Ana's own Bears", () => host.objectsNamed("Grizzly Bears", "Battlefield").some((o) => o.owner === host.player));
      expect(tappedOf(t, forests)).toEqual([]);
      expect(host.objectsNamed("Grizzly Bears", "Stack")).toEqual([]);
    } finally {
      await closeTable(t);
    }
  });
});
