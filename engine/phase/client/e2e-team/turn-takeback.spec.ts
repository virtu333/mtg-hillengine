import { test, type BrowserContext, type Page } from "@playwright/test";

import { openBrowserSeat } from "./harness/browser";
import { browserPassesUntil, closeTable, create, expect, hostCasts, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/**
 * Whose turn it is and the way to take back a play, both on the table where a
 * player looks (Dave, 2026-12-16): the turn shows as a gold dot and lit step
 * on your turn and a blue one on theirs, on the step strip and on the active
 * player's plate; Take back sits beside the main button where table help
 * allows it, as an undo in a game on this device and a request to the
 * opponent in a teammate game. While the game waits on the opponent, a held
 * Space or a held press on the main button sets up a held pass.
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

/** The table shows `side`'s turn: the label's dot, the strip, and the lit step's colour (retried: it fades in). */
async function expectTurnShown(page: Page, side: "mine" | "theirs"): Promise<void> {
  await expect(page.locator(".tt-turn").first()).toHaveAttribute("data-turn", side);
  await expect(page.locator(".tt-strip").first()).toHaveAttribute("data-turn", side);
  await expect(page.locator(".tt-strip .tt-stp.cur").first()).toHaveCSS("background-color", side === "mine" ? GOLD : THEIR_BLUE);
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
      await expectTurnShown(page, "theirs");
      await expect(plate(page, "Ana").locator(".tt-turn-dot")).toHaveCount(1);
      await expect(plate(page, "Ben").locator(".tt-turn-dot")).toHaveCount(0);

      // Ben passes through Ana's turn until his own begins.
      await browserPassesUntil(t, "Ben's turn", () => host.state?.active_player === t.me);
      await expect(page.locator(".tt-turn").first()).toHaveText("Your turn 2");
      await expectTurnShown(page, "mine");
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
      // It sits clear of the hand (review: a pill beside the main button covered the rightmost cards).
      const box = (await takeBack.boundingBox())!;
      for (const card of await page.locator(".tt-hand .tt-card").all()) {
        const c = (await card.boundingBox())!;
        const overlaps = box.x < c.x + c.width && c.x < box.x + box.width && box.y < c.y + c.height && c.y < box.y + box.height;
        expect(overlaps, "Take back overlaps a hand card").toBe(false);
      }
      await page.waitForTimeout(SETTLE);
      // Ben passes in his main phase: the game moves on.
      await page.locator("[data-main-button]").click();
      await host.until("the game to move on", () => host.waitingSeat() !== t.me || host.state?.phase !== "PreCombatMain");
      await takeBack.click();
      await host.until("a takeback request", () => host.seen.includes("TakebackRequested"));
      // The button let go of focus: Space while waiting does not ask again.
      await page.keyboard.press(" ");
      await page.waitForTimeout(500);
      expect(guest.sent.filter((type) => type === "RequestTakeback")).toHaveLength(1);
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
      // Checked on what the browser sent: the server would refuse a request in silence.
      expect(guest.sent).not.toContain("RequestTakeback");
      expect(guest.sent.length, "frames the browser sent were seen").toBeGreaterThan(0);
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

      // Two passes, each one play the game can rewind. Each position is read
      // once the game is back with Ben (his main button live again), not on
      // the way there.
      const settled = async (): Promise<string> => {
        await expect(main).toBeEnabled({ timeout: 30_000 });
        await page.waitForTimeout(SETTLE);
        return position(page);
      };
      const start = await settled();
      await main.click();
      await expect.poll(() => position(page)).not.toBe(start);
      const afterOne = await settled();
      await expect(takeBack).toBeVisible();
      await main.click();
      await expect.poll(() => position(page)).not.toBe(afterOne);
      const afterTwo = await settled();
      expect(afterTwo).not.toBe(afterOne);

      // A double-click takes back one play, not two, and its second click
      // picks nothing up from the hand.
      await takeBack.dblclick();
      await expect.poll(() => position(page)).toBe(afterOne);
      await page.waitForTimeout(1_000);
      expect(await position(page)).toBe(afterOne);
      await expect(page.locator(".tt-hand .tt-sel")).toHaveCount(0);

      // Z takes back the other; then there is nothing left to take back.
      await page.keyboard.press("z");
      await expect.poll(() => position(page)).toBe(start);
      await expect(takeBack).toHaveCount(0);
    } finally {
      await seat.context.close();
    }
  });
});

test.describe("setting up a held pass while waiting on the opponent", () => {
  /** Ana's first main phase, Ana holding priority: Ben's button says he waits. */
  async function waitingOnAna(t: Table): Promise<void> {
    await setPhase(t, "PreCombatMain", t.host.player);
    await t.host.until("Ana's priority", () => t.host.mine());
    await expect(t.guest.page.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
    await t.guest.page.waitForTimeout(SETTLE);
  }

  test("a held Space while waiting passes Ben's next window by itself; a tap does nothing", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await waitingOnAna(t);
      const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
      // A tap while waiting sets nothing up and sends nothing.
      await page.keyboard.press(" ");
      await page.waitForTimeout(500);
      await expect(pill).toHaveCount(0);
      // Held: the run is set up while Ana still has priority.
      await page.keyboard.down(" ");
      await page.waitForTimeout(800);
      await page.keyboard.up(" ");
      await expect(pill).toBeVisible();
      expect(host.mine()).toBe(true);
      // Ana passes: Ben's window comes and is passed without a click, so the game leaves main 1.
      await host.play({ type: "PassPriority" });
      await host.until("the game to leave main 1", () => host.state?.phase !== "PreCombatMain", 10_000);
    } finally {
      await closeTable(t);
    }
  });

  test("a held press on the waiting button sets one up, and it stops when Ana casts a spell", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await create(t, "Mountain", host.player, "Battlefield", 1);
      const [ritual] = await create(t, "Desperate Ritual", host.player, "Hand");
      await waitingOnAna(t);
      const waiting = page.getByRole("button", { name: "Waiting for Ana" });
      const box = (await waiting.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.waitForTimeout(800);
      await page.mouse.up();
      const pill = page.getByRole("button", { name: /Passing until Ana acts/ });
      await expect(pill).toBeVisible();
      // Ana acts: Ben is asked about her spell, not passed over it.
      await hostCasts(t, ritual);
      await host.play({ type: "PassPriority" });
      await host.until("Ben's priority over the ritual", () => host.waitingSeat() === t.me && host.state!.stack.length === 1);
      await page.waitForTimeout(1_500);
      expect(host.waitingSeat()).toBe(t.me);
      expect(host.state!.stack).toHaveLength(1);
      await expect(pill).toHaveCount(0);
    } finally {
      await closeTable(t);
    }
  });
});
