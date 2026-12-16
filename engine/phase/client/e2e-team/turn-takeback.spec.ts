import { test, type BrowserContext, type Page } from "@playwright/test";

import { openBrowserSeat } from "./harness/browser";
import { browserPassesUntil, closeTable, expect, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/**
 * Whose turn it is and the way to take back a play, both on the table where a
 * player looks (Dave, 2026-12-16): the turn shows as a gold dot and lit step
 * on your turn and a blue one on theirs, on the step strip and on the active
 * player's plate; Take back sits beside the main button where table help
 * allows it, as an undo in a game on this device and a request to the
 * opponent in a teammate game.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** Past the table's settle wait for a new window (a press sooner is ignored on purpose). */
const SETTLE = 900;

/** Ana passes whenever she has priority until stopped. */
function hostKeepsPassing(t: Table): () => Promise<void> {
  let running = true;
  const loop = (async () => {
    while (running) {
      const revision = t.host.revision;
      if (t.host.mine() && t.host.state?.waiting_for.type === "Priority") {
        await t.host.play({ type: "PassPriority" }).catch(() => undefined);
      }
      if (!running) break;
      await t.host.until("a change", () => !running || t.host.revision > revision, 500).catch(() => undefined);
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  })();
  return async () => {
    running = false;
    await loop;
  };
}

/** The plate (life, name) of the player named `name`. */
function plate(page: Page, name: string) {
  return page.locator(".tt-plate").filter({ has: page.locator(".tt-name", { hasText: name }) });
}

/** What the table says about the turn: the label, its colour, the lit step's colour. */
async function turnShown(page: Page): Promise<{ label: string; side: string | null; strip: string | null; litStep: string }> {
  const label = page.locator(".tt-turn").first();
  return {
    label: (await label.textContent()) ?? "",
    side: await label.getAttribute("data-turn"),
    strip: await page.locator(".tt-strip").first().getAttribute("data-turn"),
    litStep: await page.locator(".tt-strip .tt-stp.cur").first().evaluate((el) => getComputedStyle(el).backgroundColor),
  };
}

const GOLD = "rgb(242, 193, 78)";
const THEIR_BLUE = "rgb(141, 180, 232)";

test.describe("whose turn", () => {
  test("the strip and the active player's plate say whose turn it is, and follow the turn", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    const stopAna = hostKeepsPassing(t);
    try {
      const { host, guest } = t;
      const page = guest.page;
      // Ana is on the play: her turn 1.
      await expect(page.locator(".tt-turn").first()).toHaveText("Ana's turn 1");
      let shown = await turnShown(page);
      expect(shown).toMatchObject({ side: "theirs", strip: "theirs", litStep: THEIR_BLUE });
      await expect(plate(page, "Ana").locator(".tt-turn-dot")).toHaveCount(1);
      await expect(plate(page, "Ben").locator(".tt-turn-dot")).toHaveCount(0);

      // Ben passes through Ana's turn until his own begins.
      await browserPassesUntil(t, "Ben's turn", () => host.state?.active_player === t.me);
      await expect(page.locator(".tt-turn").first()).toHaveText("Your turn 2");
      shown = await turnShown(page);
      expect(shown).toMatchObject({ side: "mine", strip: "mine", litStep: GOLD });
      await expect(plate(page, "Ben").locator(".tt-turn-dot")).toHaveCount(1);
      await expect(plate(page, "Ana").locator(".tt-turn-dot")).toHaveCount(0);
    } finally {
      await stopAna();
      await closeTable(t);
    }
  });
});

test.describe("taking back a play in a teammate game", () => {
  test("Take back asks Ana, and her yes puts Ben's pass back", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      const takeBack = page.getByRole("button", { name: /Ask for a takeback/ });
      await expect(takeBack).toBeVisible();
      await page.waitForTimeout(SETTLE);
      // Ben passes in his main phase: the game moves on.
      await page.locator("[data-main-button]").click();
      await host.until("the game to move on", () => host.waitingSeat() !== t.me || host.state?.phase !== "PreCombatMain");
      await takeBack.click();
      await host.until("a takeback request", () => host.seen.includes("TakebackRequested"));
      host.send({ type: "RespondTakeback", data: { approve: true } });
      await host.until("Ben's main phase again", () => host.state?.phase === "PreCombatMain" && host.waitingSeat() === t.me);
      await expect(page.locator("[data-main-button]")).toBeEnabled();
    } finally {
      await closeTable(t);
    }
  });

  test("with table help off, there is no Take back and Z asks nothing", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck, { assist: "Rehearsal" });
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await host.until("Ben's priority", () => host.waitingSeat() === t.me);
      await expect(page.locator("[data-main-button]")).toBeEnabled();
      await expect(page.locator("[data-takeback]")).toHaveCount(0);
      await page.keyboard.press("z");
      await page.waitForTimeout(1_000);
      expect(host.seen).not.toContain("TakebackRequested");
      // The turn still shows.
      await expect(page.locator(".tt-turn").first()).toHaveText(/^Your turn/);
    } finally {
      await closeTable(t);
    }
  });
});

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

test.describe("taking back a play in a game on this device", () => {
  test("Take back shows once there is a play to undo, and one click undoes one play", async ({ browser }) => {
    const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck });
    await serveCards(seat.context);
    try {
      const { page } = seat;
      await page.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
      await page.waitForURL(/\/game\//);
      const hand = page.getByRole("dialog", { name: "Opening hand" });
      const first = page.getByRole("dialog", { name: "Who plays first" });
      await expect(hand.or(first)).toBeVisible({ timeout: 90_000 });
      if (await first.isVisible()) await first.getByRole("button", { name: "Play first" }).click();
      await hand.getByRole("button", { name: "Keep" }).click();

      const main = page.locator("[data-main-button]");
      const takeBack = page.getByRole("button", { name: /^Take back/ });
      await expect(main).toBeEnabled({ timeout: 30_000 });
      // Nothing played yet: nothing to take back.
      await expect(takeBack).toHaveCount(0);

      // Two passes, each one play the game can rewind.
      const start = await position(page);
      await page.waitForTimeout(SETTLE);
      await main.click();
      await expect.poll(() => position(page)).not.toBe(start);
      const afterOne = await position(page);
      await expect(takeBack).toBeVisible();
      await expect(main).toBeEnabled();
      await page.waitForTimeout(SETTLE);
      await main.click();
      await expect.poll(() => position(page)).not.toBe(afterOne);

      // A double-click takes back one play, not two.
      await takeBack.dblclick();
      await expect.poll(() => position(page)).toBe(afterOne);
      await page.waitForTimeout(1_000);
      expect(await position(page)).toBe(afterOne);

      // Z takes back the other; then there is nothing left to take back.
      await page.keyboard.press("z");
      await expect.poll(() => position(page)).toBe(start);
      await expect(takeBack).toHaveCount(0);
    } finally {
      await seat.context.close();
    }
  });
});
