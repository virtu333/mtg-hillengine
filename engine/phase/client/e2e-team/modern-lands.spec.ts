import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, castFromHand, closeTable, create, expect, pressPay, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Modern's lands, as they are played every game and rarely or never in
 * Standard: a fetch land that finds a shock land (pay 2 life or not, and an
 * opponent who answers the fetch), and a bounce land with two Amulets of
 * Vigor, tapped again each time an Amulet untaps it.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

function life(t: Table, player: number): number {
  return t.host.state!.players[player].life;
}

/** Ben's main phase with Misty Rainforest out and one Stomping Ground in his library; he fetches it. */
async function fetchStompingGround(t: Table): Promise<void> {
  const { host, guest } = t;
  const page = guest.page;
  await setPhase(t, "PreCombatMain", t.me);
  await create(t, "Stomping Ground", t.me, "Library");
  const [misty] = await create(t, "Misty Rainforest", t.me, "Battlefield");
  await expect(cardShowing(page, misty)).toBeVisible();
  await page.waitForTimeout(700);
  await cardShowing(page, misty).click();
  await host.until("the fetch on the stack", () => host.state!.stack.length === 1);
  // The cost is paid at once: 1 life and the land.
  expect(life(t, t.me)).toBe(19);
  expect(host.objectsNamed("Misty Rainforest", "Graveyard")).toHaveLength(1);
}

for (const pays of [true, false]) {
  test(`a fetched shock land ${pays ? "enters untapped for 2 life" : "enters tapped when the 2 life isn't paid"}`, async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck, { format: "Modern" });
    try {
      const { host, guest } = t;
      const page = guest.page;
      await fetchStompingGround(t);
      await browserPassesUntil(t, "the search", () => host.state!.waiting_for.type === "SearchChoice");
      const search = page.getByRole("dialog", { name: "Misty Rainforest: search your library" });
      await expect(search).toBeVisible();
      await page.waitForTimeout(500);
      await search.getByRole("button", { name: "Stomping Ground" }).click();
      await search.getByRole("button", { name: "Done" }).click();
      const choice = page.getByRole("dialog", { name: "Stomping Ground" });
      await expect(choice).toBeVisible();
      await page.waitForTimeout(500);
      await choice.getByRole("button", { name: pays ? "Pay 2 life" : "Decline" }).click();
      await host.until("the land in play", () => host.objectsNamed("Stomping Ground", "Battlefield").length === 1 && host.state!.waiting_for.type === "Priority");
      expect(host.objectsNamed("Stomping Ground", "Battlefield")[0].tapped ?? false).toBe(!pays);
      expect(life(t, t.me)).toBe(pays ? 17 : 19);
      // The land drop is still there: a fetched land was put onto the battlefield, not played.
      expect(host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });
}

test("Ben answers Ana's fetch with Stifle: the land is gone and nothing is searched", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck, { format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", host.player);
    await create(t, "Stomping Ground", host.player, "Library");
    await create(t, "Island", t.me, "Battlefield");
    await create(t, "Stifle", t.me, "Hand");
    const [misty] = await create(t, "Misty Rainforest", host.player, "Battlefield");
    await host.until("Ana's fetch to be offered", () => host.legal.some((a) => a.type === "ActivateAbility" && (a.data as { source_id: number }).source_id === misty));
    await host.play(host.legal.find((a) => a.type === "ActivateAbility" && (a.data as { source_id: number }).source_id === misty)!);
    await host.play({ type: "PassPriority" });
    await host.until("Ben's priority", () => host.waitingSeat() === t.me);
    const stack = page.getByLabel("Stack", { exact: true });
    await expect(stack).toContainText("Misty Rainforest");
    await castFromHand(page, "Stifle");
    await page.waitForTimeout(600);
    if (!(await page.getByRole("button", { name: "Pay", exact: true }).isVisible())) {
      await stack.getByRole("button", { name: /Misty Rainforest/ }).first().click();
    }
    await pressPay(page);
    await host.until("Stifle on the stack", () => host.objectsNamed("Stifle", "Stack").length === 1);
    // An ability has no card of its own: Stifle's row names the land it came from.
    await expect(stack).toContainText("Misty Rainforest ability");
    await browserPassesUntil(t, "an empty stack", () => host.state!.stack.length === 0);
    expect(host.state!.waiting_for.type).toBe("Priority");
    expect(host.objectsNamed("Stomping Ground", "Battlefield")).toHaveLength(0);
    expect(life(t, host.player)).toBe(19);
  } finally {
    await closeTable(t);
  }
});

test("two Amulets of Vigor untap a bounce land twice, and each untap is one more tap for mana", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck, { format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    const amulets = await create(t, "Amulet of Vigor", t.me, "Battlefield", 2);
    await create(t, "Forest", t.me, "Battlefield");
    await create(t, "Simic Growth Chamber", t.me, "Hand");
    const inHand = page.locator(".tt-hand").getByRole("button", { name: "Simic Growth Chamber" });
    await expect(inHand).toBeVisible();
    await page.waitForTimeout(700);
    await inHand.dblclick();
    await host.until("the triggers", () => host.objectsNamed("Simic Growth Chamber", "Battlefield").length === 1);
    const [chamber] = host.objectsNamed("Simic Growth Chamber", "Battlefield").map((o) => o.id);
    await page.waitForTimeout(700);

    const order = page.getByRole("dialog", { name: "Order your triggers" });
    if (await order.isVisible()) {
      // The land's own trigger resolves last.
      const rows = order.getByRole("listitem");
      for (let i = 0; i < 3; i++) {
        const names = await rows.allInnerTexts();
        const at = names.findIndex((text) => text.includes("Simic Growth Chamber"));
        if (at === names.length - 1) break;
        await rows.nth(at).getByRole("button", { name: "Move down" }).click();
      }
      await order.getByRole("button", { name: "Confirm" }).click();
    }
    await host.until("three triggers on the stack", () => host.state!.stack.length === 3 && host.waitingSeat() === t.me);

    for (const left of [2, 1]) {
      await browserPassesUntil(t, `an Amulet trigger resolved (${left} left)`, () => host.state!.stack.length === left && host.waitingSeat() === t.me);
      expect(host.state!.objects[String(chamber)].tapped ?? false, "untapped by the Amulet").toBe(false);
      await page.waitForTimeout(700);
      await cardShowing(page, chamber).click();
      await host.until("the bounce land tapped for mana", () => host.state!.objects[String(chamber)]?.tapped === true);
    }
    const pool = () => (host.state!.players[t.me] as unknown as { mana_pool: { mana: Array<{ color: string }> } }).mana_pool.mana.map((m) => m.color).sort();
    expect(pool()).toEqual(["Blue", "Blue", "Green", "Green"]);

    await browserPassesUntil(t, "the land to return", () => host.state!.waiting_for.type !== "Priority");
    await page.waitForTimeout(700);
    await cardShowing(page, chamber).click();
    await page.waitForTimeout(500);
    await host.until("the land back in hand", () => host.objectsNamed("Simic Growth Chamber", "Battlefield").length === 0);
    // The mana is still there to spend.
    expect(pool()).toHaveLength(4);
    expect(host.objectsNamed("Forest", "Battlefield")).toHaveLength(1);
    expect(amulets).toHaveLength(2);
  } finally {
    await closeTable(t);
  }
});
