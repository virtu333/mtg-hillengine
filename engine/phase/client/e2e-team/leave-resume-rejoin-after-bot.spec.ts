import { test } from "@playwright/test";

import { closeTable, expect, sandboxGame } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume, LR-06): this browser remembers one game
 * (the "active game" pointer) and, separately, one teammate seat (the saved
 * server session). Starting a bot or goldfish game replaces the pointer but
 * leaves the seat. The start page's "game in progress" gate and the
 * workspace's Rejoin link (/start?resume=<code>) only look at the pointer, so
 * once a bot game was started the teammate match can no longer be reached
 * from either, although this browser still holds its seat: Rejoin answers
 * "This browser has no game to go back to. The game has ended, or it was
 * played in another browser."
 */

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("Rejoin still reaches a teammate match after a goldfish game was started in between", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await expect(page.locator(".tt-event")).toBeVisible();
    const table = new URL(page.url()).pathname;
    const seat = await page.evaluate(() => localStorage.getItem("phase-ws-session"));
    expect(seat, "this browser holds the teammate seat").toContain(host.code);

    // Ana steps away for a while; Ben goldfishes while he waits. The start
    // page asks first, and says the teammate game is left unfinished.
    const cards = `${buildDataDir()}/card-data.json`;
    await guest.context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));
    await page.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(guest.deckName)}`);
    await expect(page.getByRole("heading", { name: "You have a game in progress" })).toBeVisible();
    await expect(page.getByText("Starting a new game leaves it unfinished.")).toBeVisible();
    await page.getByRole("button", { name: "Start the new game" }).click();
    await page.waitForURL((url) => url.pathname.startsWith("/game/") && url.pathname !== table && url.searchParams.get("mode") === "ai");
    const keep = page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" });
    const first = page.getByRole("dialog", { name: "Who plays first" }).getByRole("button", { name: "Play first" });
    await expect(keep.or(first)).toBeVisible({ timeout: 60_000 });

    // The teammate seat is still this browser's.
    expect(await page.evaluate(() => localStorage.getItem("phase-ws-session")), "the seat is still saved").toBe(seat);

    // The workspace's Rejoin link for the teammate match.
    const seen = host.seen.length;
    await page.goto(`/start?resume=${host.code}`);
    const noGame = page.getByRole("heading", { name: "This browser has no game to go back to" });
    const landed = async () => ((await noGame.count()) > 0 ? "no game to go back to" : new URL(page.url()).pathname === table ? "back at the table" : "loading");
    await expect.poll(landed, { timeout: 20_000 }).not.toBe("loading");
    expect(await landed(), "where Rejoin took the player who still holds the seat").toBe("back at the table");
    await host.until("Ben back at the table", () => host.seen.slice(seen).includes("OpponentReconnected"), 30_000);
  } finally {
    await closeTable(t);
  }
});
