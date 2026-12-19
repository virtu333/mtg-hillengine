import { test } from "@playwright/test";

import { hostFromStart, openBrowserSeat } from "./harness/browser";
import { expect, nextCode } from "./harness/game";
import { ProtocolSeat, copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume), LR-02.
 *
 * Ben hosts a lobby game and, while he waits for a teammate, plays a goldfish
 * game (the workspace opens every Play in a new tab). Every page of the game
 * client resumes "hosting" from the saved waiting-room seat when it loads, so
 * the goldfish tab quietly takes the waiting room's connection away from the
 * waiting tab. When Ana joins, the match starts in the goldfish tab (which is
 * thrown out of its game), the waiting tab goes on saying "Waiting for a
 * teammate", and the workspace is never told the game started.
 */

const swamps = { main: copies([60, "Swamp"]) };

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("a host who plays a goldfish game in another tab while waiting gets the match in the waiting tab", async ({ browser }) => {
  test.setTimeout(150_000);
  const code = nextCode();
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: swamps });
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  try {
    const checkIns: string[] = [];
    await seat.context.route("**/api/auth/lobby", async (route) => {
      checkIns.push(String((route.request().postDataJSON() as { status?: string }).status));
      await route.fulfill({ json: { status: "open" } });
    });
    const cards = `${buildDataDir()}/card-data.json`;
    await seat.context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));

    const waiting = seat.page;
    await hostFromStart(seat, code, "bo1");
    await expect(waiting.getByText("Waiting for a teammate")).toBeVisible();

    const goldfish = await seat.context.newPage();
    await goldfish.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
    await goldfish.waitForURL((url) => url.pathname.startsWith("/game/") && url.searchParams.get("mode") === "ai");
    const keep = goldfish.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" });
    const first = goldfish.getByRole("dialog", { name: "Who plays first" }).getByRole("button", { name: "Play first" });
    await expect(keep.or(first)).toBeVisible({ timeout: 60_000 });
    const goldfishUrl = goldfish.url();

    await ana.join(code, swamps);
    await ana.until("the match to start", () => ana.state !== null, 20_000);

    // The match opens in one of Ben's tabs.
    const isMatch = (url: string) => /\/game\/[^?]+\?mode=host/.test(url);
    const where = () => (isMatch(waiting.url()) ? "the waiting tab" : isMatch(goldfish.url()) ? "the goldfish tab" : "nowhere yet");
    await expect.poll(where, { timeout: 30_000 }).not.toBe("nowhere yet");
    expect(where(), "the tab the match opened in").toBe("the waiting tab");
    expect(goldfish.url(), "the goldfish game is left alone").toBe(goldfishUrl);
    await expect.poll(() => checkIns.includes("started"), { message: "the workspace is told the game started" }).toBe(true);
  } finally {
    ana.close();
    await seat.context.close();
  }
});

test("a host who opened and closed another page of the game client while waiting can still be joined", async ({ browser }) => {
  test.setTimeout(120_000);
  const code = nextCode();
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: swamps });
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  try {
    const checkIns: string[] = [];
    await seat.context.route("**/api/auth/lobby", async (route) => {
      checkIns.push(String((route.request().postDataJSON() as { status?: string }).status));
      await route.fulfill({ json: { status: "open" } });
    });
    const waiting = seat.page;
    await hostFromStart(seat, code, "bo1");
    await expect(waiting.getByText("Waiting for a teammate")).toBeVisible();
    await expect.poll(() => checkIns.length, { message: "the waiting page checks in" }).toBeGreaterThan(0);

    // Ben looks at the game client's home page in another tab, then closes it.
    const other = await seat.context.newPage();
    await other.goto("/");
    await expect(other.getByText("Play vs AI")).toBeVisible({ timeout: 30_000 });
    await other.waitForTimeout(3_000);
    await other.close();
    await waiting.waitForTimeout(2_000);

    // His waiting page still says the game is open, and still tells the workspace so.
    await expect(waiting.getByText("Waiting for a teammate")).toBeVisible();
    const refusal = await ana.join(code, swamps).then(() => null, (e: unknown) => String(e));
    expect(refusal, "Ana joins the game Ben's page says is waiting for her").toBeNull();
    await waiting.waitForURL(/\/game\/[^?]+\?mode=host/, { timeout: 20_000 });
  } finally {
    ana.close();
    await seat.context.close();
  }
});
