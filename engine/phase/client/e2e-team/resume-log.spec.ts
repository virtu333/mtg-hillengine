import { test, type Page } from "@playwright/test";

import { openBrowserSeat } from "./harness/browser";
import { closeTable, create, expect, hostCasts, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/**
 * Dave, 2026-12-15: after leaving a bot game and coming back with Resume, the
 * game log was empty. The log is built in the page from each action's entries;
 * neither the saved game nor the server's rejoin message carries it.
 */

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The text of the full game log, opened from the table's event line. */
async function gameLog(page: Page): Promise<string> {
  const log = page.getByRole("region", { name: "Game Log" });
  if (!await log.isVisible()) await page.locator(".tt-event").click();
  await expect(log).toBeVisible();
  return log.innerText();
}

/** Leave the game and go back to it the way the workspace's Play button does: the start page offers it. */
async function leaveAndResume(page: Page): Promise<void> {
  const game = page.url();
  await page.goto("/start?resume=1");
  await page.waitForURL((url) => url.href === game || url.pathname.startsWith("/game/"));
  await expect(page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
}

test.describe("the game log after leaving and coming back", () => {
  test("a teammate game keeps the log from before the rejoin, and goes on after it", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      await setPhase(t, "PreCombatMain", host.player);
      await create(t, "Mountain", host.player, "Battlefield", 4);
      const [desperate] = await create(t, "Desperate Ritual", host.player, "Hand");
      const [pyretic] = await create(t, "Pyretic Ritual", host.player, "Hand");
      await hostCasts(t, desperate);
      await expect.poll(() => gameLog(guest.page)).toContain("Desperate Ritual");

      await leaveAndResume(guest.page);
      expect(await gameLog(guest.page)).toContain("Desperate Ritual");

      // Entries that arrive after the rejoin follow the earlier ones.
      await hostCasts(t, pyretic);
      await expect.poll(() => gameLog(guest.page)).toContain("Pyretic Ritual");
      const log = await gameLog(guest.page);
      expect(log.indexOf("Desperate Ritual")).toBeLessThan(log.lastIndexOf("Pyretic Ritual"));

      // A plain reload is the same return.
      await guest.page.reload();
      await expect(guest.page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
      const reloaded = await gameLog(guest.page);
      expect(reloaded).toContain("Desperate Ritual");
      expect(reloaded).toContain("Pyretic Ritual");
    } finally {
      await closeTable(t);
    }
  });

  test("a goldfish game in the browser keeps its log after Resume", async ({ browser }) => {
    const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
    try {
      const { page } = seat;
      // The browser's own engine reads the same cards the test server plays with.
      const cards = `${buildDataDir()}/card-data.json`;
      await seat.context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));
      await page.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
      await page.waitForURL(/\/game\//);
      const keep = page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" });
      const first = page.getByRole("dialog", { name: "Who plays first" });
      await expect(keep.or(first.getByRole("button", { name: "Play first" }))).toBeVisible({ timeout: 60_000 });
      if (await first.isVisible()) await first.getByRole("button", { name: "Play first" }).click();
      await keep.click();
      // The game's start is in the log (who plays first, the opening hands).
      await expect(page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
      const before = await gameLog(page);
      expect(before.trim().length).toBeGreaterThan(0);

      await leaveAndResume(page);
      const after = await gameLog(page);
      for (const line of before.split("\n").filter((l) => l.trim())) expect(after).toContain(line);
    } finally {
      await seat.context.close();
    }
  });
});
