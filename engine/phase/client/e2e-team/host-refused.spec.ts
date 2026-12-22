import { test } from "@playwright/test";

import { hostFromStart, openBrowserSeat } from "./harness/browser";
import { expect, nextCode } from "./harness/game";
import { copies, type DeckList } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-21. When the server refused the host's deck, the start page said
 * "Couldn't open the game" and nothing about why.
 */

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const refused: [string, DeckList, RegExp][] = [
  ["no sideboard in a best of three", { main: copies([60, "Mountain"]) }, /sideboard/i],
  ["a 58-card deck", { main: copies([58, "Mountain"]), sideboard: copies([15, "Mountain"]) }, /found 58/],
];
for (const [label, deck, reason] of refused) {
  test(`the start page says why the server refused ${label}`, async ({ browser }) => {
    const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
    try {
      await hostFromStart(seat, nextCode(), "bo3");
      await expect(seat.page.getByRole("heading", { name: "Couldn't open the game" })).toBeVisible();
      await expect(seat.page.locator(".tt-start-error")).toHaveText(reason);
    } finally {
      await seat.context.close();
    }
  });
}
