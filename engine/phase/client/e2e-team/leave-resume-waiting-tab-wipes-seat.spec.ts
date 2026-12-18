import { test } from "@playwright/test";

import { hostFromStart, openBrowserSeat } from "./harness/browser";
import { expect, nextCode } from "./harness/game";
import { ProtocolSeat, copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume), LR-01.
 *
 * Ben hosts a lobby game and waits. Nobody comes, Ana has opened a game of her
 * own, and Ben joins hers from the workspace (which opens the game client in a
 * new tab and closes Ben's own lobby game, as /api/play does for every join).
 * Ben's old "Waiting for a teammate" tab learns at its next 15 s check-in that
 * its game is closed and gives it up: and with it the browser's one saved
 * seat, which by now is the seat of the match Ben is playing in the other tab.
 * A reload of the match (or Rejoin from the workspace) then has no seat.
 */

const swamps = { main: copies([60, "Swamp"]) };

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("a waiting page that learns its lobby game was closed leaves the seat of the match in the other tab alone", async ({ browser }) => {
  test.setTimeout(120_000);
  const mine = nextCode();
  const hers = nextCode();
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: swamps });
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  try {
    // The workspace's check-in endpoint: "open" until Ben joins Ana's game, "closed" from then on.
    let lobbyStatus = "open";
    await seat.context.route("**/api/auth/lobby", (route) => route.fulfill({ json: { status: lobbyStatus } }));
    await seat.context.route("**/api/auth/lobby/leave", (route) => route.fulfill({ json: { ok: true } }));

    const waiting = seat.page;
    await hostFromStart(seat, mine, "bo1");
    await expect(waiting.getByText("Waiting for a teammate")).toBeVisible();

    await ana.host(swamps, { code: hers, sandbox: true });
    lobbyStatus = "closed";
    const match = await seat.context.newPage();
    await match.goto(`/start?vs=teammate&match=bo1&join=${hers}&deck=${encodeURIComponent(seat.deckName)}`);
    await match.waitForURL(/\/game\//);
    await ana.until("the match to start", () => ana.state !== null, 20_000);
    const savedCode = () => match.evaluate(() => {
      const raw = localStorage.getItem("phase-ws-session");
      return raw ? (JSON.parse(raw) as { gameCode?: string }).gameCode ?? null : null;
    });
    await expect.poll(savedCode, { message: "the match's seat is saved once it starts" }).toBe(hers);

    // The waiting tab's next check-in (every 15 s) is told its game is closed.
    await expect(waiting.getByText("This game is closed")).toBeVisible({ timeout: 30_000 });
    expect(await savedCode(), "the seat this browser holds in the match being played in the other tab").toBe(hers);

    // And the match survives a reload.
    const before = ana.seen.length;
    await match.reload();
    await ana.until("Ben back in his seat after the reload", () => ana.seen.slice(before).includes("OpponentReconnected"), 20_000);
  } finally {
    ana.close();
    await seat.context.close();
  }
});

test("hosting again, with a teammate who joins at once, leaves the host's seat in the match alone", async ({ browser }) => {
  test.setTimeout(120_000);
  const firstCode = nextCode();
  const secondCode = nextCode();
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: swamps });
  const ana = await ProtocolSeat.connect(server.url, "Ana");
  try {
    // The workspace keeps one open game per player: hosting again closes the first (app.ts closeOpenGamesOf).
    let hostedAgain = false;
    await seat.context.route("**/api/auth/lobby", (route) => {
      const id = (route.request().postDataJSON() as { id?: string }).id;
      return route.fulfill({ json: { status: hostedAgain && id === `e2e-${firstCode}` ? "closed" : "open" } });
    });

    const first = seat.page;
    await hostFromStart(seat, firstCode, "bo1");
    await expect(first.getByText("Waiting for a teammate")).toBeVisible();

    // Ben hosts again (say, with another deck); the workspace opens the new game in a new tab.
    hostedAgain = true;
    const second = await seat.context.newPage();
    await second.goto(`/start?vs=teammate&match=bo1&lobby=e2e-${secondCode}&code=${secondCode}&deck=${encodeURIComponent(seat.deckName)}`);
    await expect(second.getByText("Waiting for a teammate")).toBeVisible({ timeout: 30_000 });

    // Ana, who was waiting for it, joins at once.
    await ana.join(secondCode, swamps);
    await second.waitForURL(/\/game\/[^?]+\?mode=host/, { timeout: 20_000 });
    const savedCode = () => second.evaluate(() => {
      const raw = localStorage.getItem("phase-ws-session");
      return raw ? (JSON.parse(raw) as { gameCode?: string }).gameCode ?? null : null;
    });
    await expect.poll(savedCode, { message: "the match's seat is saved once it starts" }).toBe(secondCode);

    // The first tab's next check-in (every 15 s) is told its game is closed.
    await expect(first.getByText("This game is closed")).toBeVisible({ timeout: 30_000 });
    expect(await savedCode(), "the host's seat in the match that is being played").toBe(secondCode);
  } finally {
    ana.close();
    await seat.context.close();
  }
});
