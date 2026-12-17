import { test, type Page } from "@playwright/test";

import { cardShowing, closeTable, create, expect, mainButton, pressPay, sandboxGame, setPhase, type Table } from "./harness/game";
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

/** The browser seat clicks an untapped Forest (or pile of them) during the payment; its table shows one more tapped. */
async function tapAnotherForest(t: Table, forests: number[]): Promise<void> {
  const page = t.guest.page;
  const before = (await tappedOnTable(page, forests)).length;
  const id = await page.evaluate((ids) => {
    for (const card of Array.from(document.querySelectorAll("[data-object-id], [data-motion-members]"))) {
      if (card.classList.contains("tt-tapped")) continue;
      const members = card.getAttribute("data-motion-members")?.split(" ") ?? [card.getAttribute("data-object-id")];
      const hit = members.map(Number).find((m) => ids.includes(m));
      if (hit != null) return hit;
    }
    return null;
  }, forests);
  expect(id, "an untapped Forest on the table").not.toBeNull();
  await cardShowing(page, id!).click();
  await expect.poll(() => tappedOnTable(page, forests)).toHaveLength(before + 1);
}

/** The mana the pay button says is still owed ("" once the pool covers the cost). */
function owed(page: Page): Promise<string> {
  return page.evaluate(() => document.querySelector(".tt-owed")?.getAttribute("data-owed") ?? "");
}

/**
 * Forests whose middle a click would not reach: something else is drawn on
 * top of them there (a payment window, a bar).
 */
function coveredForests(page: Page, forests: number[]): Promise<number[]> {
  return page.evaluate((ids) => {
    const covered: number[] = [];
    for (const card of Array.from(document.querySelectorAll("[data-object-id], [data-motion-members]"))) {
      const members = (card.getAttribute("data-motion-members")?.split(" ") ?? [card.getAttribute("data-object-id")]).map(Number);
      const mine = members.filter((m) => ids.includes(m));
      if (mine.length === 0) continue;
      const box = card.getBoundingClientRect();
      const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      if (!hit || !card.contains(hit)) covered.push(...mine);
    }
    return covered;
  }, forests);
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
      // Pay says what is still owed: all of {1}{G}.
      await expect.poll(() => owed(page)).toBe("1 G");

      // The three Forests sit in one pile: a click taps whichever the pile gives.
      await tapOneForest(t, forests);
      // The Forest's green paid the {G}.
      await expect.poll(() => owed(page)).toBe("1");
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

  test("nothing covers the lands while paying, the cost shrinks per land, and Enter pays", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const forests = await castBears(t);
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      // Past the guard that drops a press right after the button changes (Cast to Pay).
      await page.waitForTimeout(500);
      // No payment window over the board: the bar is the main button and a Cancel pill.
      await expect(page.getByText("Pay Mana Cost")).toHaveCount(0);
      expect(await coveredForests(page, forests)).toEqual([]);

      await tapOneForest(t, forests);
      expect(await coveredForests(page, forests)).toEqual([]);
      await tapAnotherForest(t, forests);
      // The pool covers {1}{G}: nothing is owed.
      await expect.poll(() => owed(page)).toBe("");
      // Enter right after the last land: a land tapped doesn't restart that guard.
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeEnabled();
      await page.keyboard.press("Enter");
      await host.until("Grizzly Bears on the stack", () => host.objectsNamed("Grizzly Bears", "Stack").length === 1);
      // Only the two Forests tapped by hand: Pay had nothing left to tap.
      expect(tappedOf(t, forests)).toHaveLength(2);
    } finally {
      await closeTable(t);
    }
  });

  for (const [pick, left] of [["R", "Black"], ["B", "Red"]] as const) {
    test(`floating mana clicked on the plate is what Pay spends ({${pick}} spent, ${left} left)`, async ({ browser }) => {
      const t = await sandboxGame(browser, server, deck);
      try {
        const { host, guest } = t;
        const page = guest.page;
        await setPhase(t, "PreCombatMain", t.me);
        const [mountain] = await create(t, "Mountain", t.me, "Battlefield");
        const [swamp] = await create(t, "Swamp", t.me, "Battlefield");
        await create(t, "Bonesplitter", t.me, "Hand");
        await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
        // Black and red floating before the cast: either could pay its {1}.
        // (Past the guard that drops a press on a card that just moved into place.)
        await expect(cardShowing(page, swamp)).toBeVisible();
        await page.waitForTimeout(500);
        await cardShowing(page, mountain).click();
        await host.until("Mountain tapped", () => host.state!.objects[String(mountain)]?.tapped === true);
        await page.waitForTimeout(500);
        await cardShowing(page, swamp).click();
        await host.until("Swamp tapped", () => host.state!.objects[String(swamp)]?.tapped === true);
        const card = page.locator(".tt-hand").getByRole("button", { name: "Bonesplitter" });
        await expect(card).toBeVisible();
        await page.waitForTimeout(500);
        await card.click();
        const cast = mainButton(page, "Cast Bonesplitter");
        await expect(cast).toBeVisible();
        await page.waitForTimeout(500);
        await cast.click();
        await expect(mainButton(page, "Pay")).toBeVisible();

        await expect(page.getByRole("button", { name: "Spend {R}" })).toBeVisible();
        await expect(page.getByRole("button", { name: "Spend {B}" })).toBeVisible();

        // The player moves one onto the spell, then Pays.
        const spend = page.getByRole("button", { name: `Spend {${pick}}` });
        const box = (await spend.boundingBox())!;
        await spend.click();
        await expect(page.getByRole("button", { name: `Keep {${pick}}` })).toBeVisible();
        // A second press on the same spot (a double-click, an impatient player)
        // must not take the pick back.
        await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
        await page.waitForTimeout(500);
        await expect(page.getByRole("button", { name: `Keep {${pick}}` })).toBeVisible();
        await pressPay(page);
        await host.until("Bonesplitter on the stack", () => host.objectsNamed("Bonesplitter", "Stack").length === 1);
        const payer = host.state!.players[t.me] as unknown as { mana_pool: { mana: Array<{ color: string }> } };
        const pool = payer.mana_pool.mana.map((unit) => unit.color);
        expect(pool).toEqual([left]);
      } finally {
        await closeTable(t);
      }
    });
  }

  test("Esc cancels the payment", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      const forests = await castBears(t);
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
      await tapOneForest(t, forests);
      await page.keyboard.press("Escape");
      await expect(page.locator(".tt-hand").getByRole("button", { name: "Grizzly Bears" })).toBeVisible();
      await expect(page.getByRole("button", { name: "Pay", exact: true })).toHaveCount(0);
      await expect.poll(() => tappedOnTable(page, forests)).toEqual([]);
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
