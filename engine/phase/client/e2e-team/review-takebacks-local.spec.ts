import { test, type BrowserContext, type Page } from "@playwright/test";

import { openBrowserSeat } from "./harness/browser";
import { expect } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/*
 * Whole-table review 2026-12-18, takebacks: Take back in a game on this
 * device (goldfish), where it is an undo with no one to ask.
 */

const deck = { main: copies([60, "Forest"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The browser's own engine reads the same cards the test server plays with. */
async function serveCards(context: BrowserContext): Promise<void> {
  const cards = `${buildDataDir()}/card-data.json`;
  await context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));
}

/** Where a local game stands, as the table shows it: the turn and the lit step. */
async function position(page: Page): Promise<string> {
  const turn = (await page.locator(".tt-turn").first().textContent()) ?? "";
  const step = (await page.locator(".tt-strip .tt-stp.cur").first().textContent()) ?? "";
  return `${turn} / ${step}`;
}

test("Take back after a land drop takes back the land, not the turn so far", async ({ browser }) => {
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
  await serveCards(seat.context);
  try {
    const { page } = seat;
    await page.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
    await page.waitForURL(/\/game\//);
    const hand = page.getByRole("dialog", { name: "Opening hand" });
    const first = page.getByRole("dialog", { name: "Who plays first" });
    const main = page.locator("[data-main-button]");
    await expect(hand.or(first)).toBeVisible({ timeout: 90_000 });
    await expect(async () => {
      if (await first.isVisible()) await first.getByRole("button", { name: "Draw first" }).click();
      else if (await hand.isVisible()) await hand.getByRole("button", { name: "Keep" }).click();
      await expect(main).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 60_000 });

    /** A position that has held for 2 s with Ben's button live. */
    const settled = async (): Promise<string> => {
      let seen = "";
      await expect(async () => {
        await expect(main).not.toHaveText(/^Waiting/, { timeout: 1_000 });
        const now = await position(page);
        if (now !== seen) {
          seen = now;
          throw new Error(`still moving: ${now}`);
        }
      }).toPass({ intervals: [2_000], timeout: 30_000 });
      return seen;
    };
    const cardsInHand = () => page.locator(".tt-hand").getByRole("button", { name: "Forest" }).count();
    const trail: string[] = [];

    // Pass through the bot's turn to Ben's own first main phase.
    let now = await settled();
    trail.push(now);
    for (let i = 0; i < 12 && !/^Your turn/i.test(now); i++) {
      await expect(main).not.toHaveClass(/tt-arriving/);
      await main.click();
      await expect.poll(() => position(page), { timeout: 15_000 }).not.toBe(now);
      now = await settled();
      trail.push(now);
    }
    console.log(`local: positions passed through: ${trail.join(" -> ")}`);
    expect(now, "reach guard: Ben's own turn").toMatch(/^Your turn/i);
    const before = now;
    const held = await cardsInHand();

    // Ben plays a land.
    await page.locator(".tt-hand").getByRole("button", { name: "Forest" }).first().click();
    const play = page.getByRole("button", { name: /^Play Forest/ });
    await expect(play).toBeVisible();
    await page.waitForTimeout(500);
    await play.click();
    await expect.poll(cardsInHand).toBe(held - 1);
    expect(await settled(), "reach guard: the land drop did not move the game on").toBe(before);

    // Take back: the land comes back to hand, and nothing else changes.
    const takeBack = page.getByRole("button", { name: /^Take back/ });
    const offered = await takeBack.isVisible();
    if (offered) await takeBack.click();
    await page.waitForTimeout(2_500);
    const after = await position(page);
    console.log(`local: before the land ${before} with ${held} in hand; Take back offered ${offered}; after it ${after} with ${await cardsInHand()} in hand`);
    expect(offered, "there is no Take back for the land just played").toBe(true);
    expect(after, "Take back went back further than the land drop").toBe(before);
    expect(await cardsInHand()).toBe(held);
  } finally {
    await seat.context.close();
  }
});
