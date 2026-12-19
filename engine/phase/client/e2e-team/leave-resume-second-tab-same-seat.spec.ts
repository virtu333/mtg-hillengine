import { test } from "@playwright/test";

import { closeTable, expect, sandboxGame } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume), LR-05.
 *
 * Ben has the match open and opens it a second time (the workspace's Rejoin
 * link, a duplicated tab). The second tab takes the seat and the server sends
 * the first tab's connection nothing more. The first tab used to keep showing
 * the board as it was, as if live. Tabs of one browser now tell each other
 * (seatTabs.ts): the tab that lost the seat takes its table down and says so,
 * and Ben can move the seat back to it.
 */

const swamps = { main: copies([60, "Swamp"]) };

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const notice = "This game was opened in another tab";

test("a tab whose seat was taken by another tab says so, and can take the seat back", async ({ browser }) => {
  test.setTimeout(120_000);
  const t = await sandboxGame(browser, server, swamps);
  try {
    const { host, guest } = t;
    const first = guest.page;
    await expect(first.locator(".tt-event")).toBeVisible();

    let seen = host.seen.length;
    const second = await guest.context.newPage();
    await second.goto(first.url());
    await expect(second.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
    await host.until("the second tab in the seat", () => host.seen.slice(seen).includes("OpponentReconnected"), 20_000);

    // The first tab no longer shows a board that looks live.
    await expect(first.getByText(notice)).toBeVisible();
    await expect(first.locator(".tt-event")).toHaveCount(0);
    await expect(second.getByText(notice)).toHaveCount(0);
    // Its connection going away is not Ben leaving: the second tab has the seat.
    await first.waitForTimeout(2_000);
    expect(host.seen.slice(seen), "Ana is not told Ben left").not.toContain("OpponentDisconnected");

    // Ben moves the seat back to the first tab; now the second one says so.
    seen = host.seen.length;
    await first.getByRole("button", { name: "Play in this tab" }).click();
    await expect(first.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
    await host.until("the first tab in the seat again", () => host.seen.slice(seen).includes("OpponentReconnected"), 20_000);
    await expect(second.getByText(notice)).toBeVisible();
    await expect(first.getByText(notice)).toHaveCount(0);

    // Closing the tab that lost the seat changes nothing for Ana.
    seen = host.seen.length;
    await second.close();
    await first.waitForTimeout(2_000);
    expect(host.seen.slice(seen), "Ana is not told Ben left").not.toContain("OpponentDisconnected");
    await expect(first.locator(".tt-event")).toBeVisible();
  } finally {
    await closeTable(t);
  }
});
