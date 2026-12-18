import { test } from "@playwright/test";

import { closeTable, expect, knownBug, sandboxGame } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume), LR-05.
 *
 * Ben has the match open and opens it a second time (the workspace's Rejoin
 * link, a duplicated tab). The second tab takes the seat; the server sends
 * the first tab's connection nothing more, and the first tab is never told:
 * it keeps showing the board as it was, as if live. When Ben closes the second
 * tab, the first one does not take the seat back either: Ana is told Ben left
 * while Ben looks at a table that says "Waiting for Ana".
 */

const swamps = { main: copies([60, "Swamp"]) };

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("a tab whose seat was taken by another tab says so, or takes the seat back when that tab closes", async ({ browser }) => {
  knownBug("LR-05: a superseded tab keeps a frozen board with no notice and never reconnects, so the opponent sees the player as gone");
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

    seen = host.seen.length;
    await second.close();
    await host.until("Ana told Ben left", () => host.seen.slice(seen).includes("OpponentDisconnected"), 20_000);

    // Ben is still looking at the first tab. It either takes his seat back or tells him it is not connected.
    const says = first.getByText(/another tab|another window|elsewhere|not connected|disconnected|reconnect|lost connection|open in/i);
    const what = async () => (host.seen.slice(seen).includes("OpponentReconnected") ? "took the seat back" : (await says.count()) > 0 ? "says it is not live" : "silent, and looks live");
    await expect.poll(what, { timeout: 40_000, message: "what the first tab does once it is the only one open" }).not.toBe("silent, and looks live");
  } finally {
    await closeTable(t);
  }
});
