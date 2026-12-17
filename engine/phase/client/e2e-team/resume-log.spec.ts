import { test, type Page } from "@playwright/test";

import { hostFromStart, openBrowserSeat } from "./harness/browser";
import { browserPassesUntil, closeTable, create, expect, hostCasts, mulliganEntry, nextCode, sandboxGame, setPhase } from "./harness/game";
import { copies, ProtocolSeat } from "./harness/seat";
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
  const log = page.getByRole("region", { name: "Game Log", exact: true });
  if (!await log.isVisible()) await page.locator(".tt-event").click();
  await expect(log).toBeVisible();
  return log.innerText();
}

/**
 * Whether this browser has saved a log line containing `text` for the game it
 * shows. A player can leave at any moment; the test leaves once the save is
 * there, so it tests the return, not how fast the save is.
 */
async function savedLogHas(page: Page, text: string): Promise<boolean> {
  const gameId = new URL(page.url()).pathname.split("/").pop()!;
  return page.evaluate(([id, wanted]) => new Promise<boolean>((resolve) => {
    const open = indexedDB.open("phase-game-log", 1);
    open.onupgradeneeded = () => open.result.createObjectStore("logs");
    open.onerror = () => resolve(false);
    open.onsuccess = () => {
      const read = open.result.transaction("logs").objectStore("logs").get(id);
      read.onsuccess = () => {
        open.result.close();
        resolve(JSON.stringify(read.result?.entries ?? []).includes(wanted));
      };
      read.onerror = () => resolve(false);
    };
  }), [gameId, text] as const);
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
      await expect.poll(() => savedLogHas(guest.page, "Desperate Ritual")).toBe(true);

      await leaveAndResume(guest.page);
      expect(await gameLog(guest.page)).toContain("Desperate Ritual");
      // The saved log shows before the seat is back on the server; Ana acts
      // once Ben's table has the server's state again (the spell on the stack).
      await expect(guest.page.getByLabel("Stack")).toContainText("Desperate Ritual", { timeout: 30_000 });

      // Entries that arrive after the rejoin follow the earlier ones.
      await host.until("Ben back at the table", () => host.seen.includes("OpponentReconnected"));
      // Ben's table sends its stops once it is back. If that lands first,
      // play() returns on Ben's revision and the server then refuses Ana's
      // cast as made against the old one: she casts again, as a player would.
      for (let attempt = 0; host.state!.stack.length < 2; attempt++) {
        if (attempt === 3) throw new Error(`Ana's second spell was refused 3 times: ${JSON.stringify(host.rejected.at(-1))}`);
        const refusals = host.rejected.length;
        await hostCasts(t, pyretic).catch(() => undefined);
        await host.until("Ana's cast landed or was refused", () => host.state!.stack.length === 2 || host.rejected.length > refusals);
      }
      await expect(guest.page.getByLabel("Stack"), "Ben's table got the spell").toContainText("Pyretic Ritual");
      await expect.poll(() => gameLog(guest.page)).toContain("Pyretic Ritual");
      const log = await gameLog(guest.page);
      expect(log.indexOf("Desperate Ritual")).toBeLessThan(log.lastIndexOf("Pyretic Ritual"));

      // A plain reload is the same return.
      await expect.poll(() => savedLogHas(guest.page, "Pyretic Ritual")).toBe(true);
      await guest.page.reload();
      await expect(guest.page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
      const reloaded = await gameLog(guest.page);
      expect(reloaded).toContain("Desperate Ritual");
      expect(reloaded).toContain("Pyretic Ritual");
    } finally {
      await closeTable(t);
    }
  });

  test("the seat that hosted a teammate game keeps its log too", async ({ browser }) => {
    // Review 2026-12-15: a hosting page never runs the joiner's start-up, so
    // it never knew which game's log to keep.
    const code = nextCode();
    const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
    const ana = await ProtocolSeat.connect(server.url, "Ana");
    try {
      const { page } = seat;
      await hostFromStart(seat, code, "bo1");
      await expect(page.getByText("Waiting for a teammate")).toBeVisible();
      await ana.join(code, deck);
      await page.waitForURL(/\/game\//);
      const first = page.getByRole("dialog", { name: "Who plays first" });
      await ana.until("the play/draw choice", () => ana.state?.waiting_for.type === "ChooseStartingPlayer");
      if (ana.mine()) await ana.play({ type: "ChooseStartingPlayer", data: { player: ana.player } });
      else await first.getByRole("button", { name: "Draw first" }).click();
      await ana.until("the mulligan step", () => ana.state?.waiting_for.type === "MulliganDecision");
      const t = { host: ana, guest: seat, me: 1 - ana.player };
      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" }).click();
      await ana.until("Ben's keep", () => ana.state?.waiting_for.type !== "MulliganDecision" || mulliganEntry(t) === undefined);
      await ana.play({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
      // Ana plays first: she passes through her opening steps to her main phase and plays a land.
      await browserPassesUntil(t, "Ana's main phase", () => ana.mine() && ana.legal.some((a) => a.type === "PlayLand"));
      const land = ana.legal.find((a) => a.type === "PlayLand");
      if (!land) throw new Error(`no land to play: ${JSON.stringify(ana.state?.waiting_for)}`);
      await ana.play(land);
      await expect.poll(() => gameLog(page)).toContain("Swamp");
      await expect.poll(() => savedLogHas(page, "Swamp")).toBe(true);

      await page.reload();
      await expect(page.locator(".tt-event")).toBeVisible({ timeout: 30_000 });
      expect(await gameLog(page)).toContain("Swamp");
    } finally {
      ana.close();
      await seat.context.close();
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

      const last = before.split("\n").filter((l) => l.trim()).at(-1)!;
      await expect.poll(() => savedLogHas(page, last.split(" ").at(-1)!)).toBe(true);
      await leaveAndResume(page);
      const after = await gameLog(page);
      for (const line of before.split("\n").filter((l) => l.trim())) expect(after).toContain(line);
    } finally {
      await seat.context.close();
    }
  });
});
