import { test, type BrowserContext, type WebSocketRoute } from "@playwright/test";

import { joinFromStart, openBrowserSeat } from "./harness/browser";
import { choosePlayFirst, closeTable, expect, keepBoth, nextCode, sandboxGame, type Table } from "./harness/game";
import { ProtocolSeat, copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (leave/resume, LR-03 and LR-04): whether the opponent is
 * at the table is only ever told as an event to seats connected at that
 * moment (OpponentDisconnected / OpponentReconnected). The rejoin message
 * carries nothing about it, so a seat that was itself away when the other
 * seat left or came back shows the wrong thing until its page is reloaded:
 *
 *  - no "left" notice at all for a player who comes back to a table the
 *    opponent has left (both closed their tabs; one returns), and
 *  - a "left" notice that never goes away when the opponent came back while
 *    this player's own connection was down. The notice covers the table.
 */

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The protocol seat comes back after `close()` (which marks it closed for good). */
async function comeBack(seat: ProtocolSeat): Promise<void> {
  (seat as unknown as { closedBy: string | null }).closedBy = null;
  await seat.reconnect();
}

/** The browser seat's game socket, routed through the test so its connection can be cut and held down. */
interface Line {
  /** Cut every open socket of the page and refuse new ones until `restore`. */
  cut(): Promise<void>;
  restore(): void;
}

async function routeSockets(context: BrowserContext): Promise<Line> {
  const open = new Set<WebSocketRoute>();
  let down = false;
  await context.routeWebSocket(/\/ws$/, (ws) => {
    if (down) {
      void ws.close({ code: 1001, reason: "offline" });
      return;
    }
    ws.connectToServer();
    open.add(ws);
    ws.onClose(() => { open.delete(ws); });
  });
  return {
    cut: async () => {
      down = true;
      await Promise.all([...open].map((ws) => ws.close({ code: 1001, reason: "offline" }).catch(() => undefined)));
      open.clear();
    },
    restore: () => { down = false; },
  };
}

/** `sandboxGame`, with the browser seat's sockets routed through the test. */
async function sandboxGameOnALine(browser: Parameters<typeof sandboxGame>[0]): Promise<{ t: Table; line: Line }> {
  const code = nextCode();
  const host = await ProtocolSeat.connect(server.url, "Ana");
  await host.host(deck, { code, sandbox: true });
  const guest = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
  const line = await routeSockets(guest.context);
  await joinFromStart(guest, code, "bo1");
  await host.until("the game to start", () => host.state !== null);
  const t: Table = { host, guest, me: 1 - host.player };
  await choosePlayFirst(t, false);
  await keepBoth(t);
  return { t, line };
}

test.describe("the notice that the opponent left", () => {
  test("a player who comes back to a table the opponent has left is told she is away", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const page = t.guest.page;
      const away = page.getByRole("dialog", { name: /left$/ });
      t.host.close();
      // While Ben is at the table when she goes, he is told.
      await expect(away).toBeVisible();

      // Ben leaves too and comes back (a reload is the same return as Rejoin).
      await page.reload();
      await expect(page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
      // Ana is still away: the table says so, as it did before he left.
      await expect(away).toBeVisible({ timeout: 10_000 });
    } finally {
      await closeTable(t);
    }
  });

  test("the notice goes away when the opponent came back while this player's connection was down", async ({ browser }) => {
    const { t, line } = await sandboxGameOnALine(browser);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const away = page.getByRole("dialog", { name: /left$/ });
      host.close();
      await expect(away).toBeVisible();

      // Ben's connection drops (laptop lid, Wi-Fi). Ana comes back meanwhile.
      const seenBefore = host.seen.length;
      await line.cut();
      await comeBack(host);
      // Ben's connection returns; his table reconnects by itself.
      line.restore();
      await host.until("Ben back at the table", () => host.seen.slice(seenBefore).includes("OpponentReconnected"), 60_000);
      // Both are at the table now: nothing says Ana left, and the table is not covered.
      await expect(away).toHaveCount(0, { timeout: 10_000 });
    } finally {
      await closeTable(t);
    }
  });
});
