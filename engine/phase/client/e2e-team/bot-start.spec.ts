import { test, type BrowserContext, type Page } from "@playwright/test";

import { openBrowserSeat, type BrowserSeat } from "./harness/browser";
import { expect } from "./harness/game";
import { copies } from "./harness/seat";
import { buildDataDir, startServer, type RunningServer } from "./harness/server";

/**
 * Starting a game against the bot from the workspace's Play link (outside
 * review, 2026-12-16): the bot plays the deck that was picked for it or the
 * game doesn't start, and the player plays the deck their own link named,
 * whatever another tab does meanwhile.
 */

let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

function grouped(names: string[]): Array<{ count: number; name: string }> {
  const counts = new Map<string, number>();
  for (const n of names) counts.set(n, (counts.get(n) ?? 0) + 1);
  return [...counts].map(([name, count]) => ({ count, name }));
}

/** A deck saved the way the team's Standard feed saves it, so the start page can deal it to the bot. */
async function saveTeamDeck(page: Page, name: string, main: string[], sideboard: string[] = []): Promise<void> {
  await page.evaluate(([deckName, saved]) => {
    localStorage.setItem(`phase-deck:${deckName}`, saved);
    const origins = JSON.parse(localStorage.getItem("phase-feed-deck-origins") ?? "{}") as Record<string, string>;
    origins[deckName] = "team-decks";
    localStorage.setItem("phase-feed-deck-origins", JSON.stringify(origins));
  }, [name, JSON.stringify({ main: grouped(main), sideboard: grouped(sideboard), format: "Standard" })] as const);
}

/** A deck of the player's own, saved in this browser. */
async function saveOwnDeck(page: Page, name: string, main: string[]): Promise<void> {
  await page.evaluate(([deckName, saved]) => {
    localStorage.setItem(`phase-deck:${deckName}`, saved);
  }, [name, JSON.stringify({ main: grouped(main), sideboard: [], format: "Standard" })] as const);
}

/** The browser's own engine reads the same cards the test server plays with. */
async function serveCards(context: BrowserContext): Promise<void> {
  const cards = `${buildDataDir()}/card-data.json`;
  await context.route("**/card-data.json", (route) => route.fulfill({ path: cards, contentType: "application/json" }));
}

async function openSeat(browser: Parameters<typeof openBrowserSeat>[0], main: string[], sideboard: string[] = []): Promise<BrowserSeat> {
  const seat = await openBrowserSeat(browser, { name: "Ben", serverUrl: server.url, deck: { main, sideboard } });
  await serveCards(seat.context);
  // A first page load so the seeded storage exists before the test adds to it.
  await seat.page.goto("/start?resume=1");
  return seat;
}

test.describe("starting a game against the bot", () => {
  test("a bot deck that can't play this match stops the start and says why; no other deck is dealt", async ({ browser }) => {
    // The review picked a 60-card deck with no sideboard for a best-of-three
    // match: the engine left it out of the bot's decks, and a random deck played.
    const seat = await openSeat(browser, copies([60, "Forest"]), copies([15, "Forest"]));
    try {
      const { page } = seat;
      await saveTeamDeck(page, "Bot Sixty", copies([60, "Mountain"]));
      await page.goto(`/start?vs=bot&match=bo3&deck=${encodeURIComponent(seat.deckName)}&bot=${encodeURIComponent("Bot Sixty")}`);
      await expect(page.getByRole("heading", { name: "The game couldn't start" })).toBeVisible({ timeout: 90_000 });
      await expect(page.locator(".tt-start-error")).toContainText("Bot Sixty");
      await expect(page.locator(".tt-start-error")).toContainText("Random");
      expect(new URL(page.url()).pathname).toBe("/start");
    } finally {
      await seat.context.close();
    }
  });

  test("another tab's Play link while the game loads doesn't change the player's deck", async ({ browser }) => {
    // The review started a bot game with a Forest deck, opened a second Play
    // link for a Mountain deck while the first was loading, closed it, and was
    // dealt Mountains in the first game.
    const seat = await openSeat(browser, copies([60, "Forest"]));
    try {
      const { page, context } = seat;
      await saveOwnDeck(page, "Mountain deck", copies([60, "Mountain"]));
      // The bot's deck isn't in this browser yet, so the first tab waits for it.
      await page.goto(`/start?vs=bot&match=bo1&deck=${encodeURIComponent(seat.deckName)}&bot=${encodeURIComponent("Late Bot")}`);
      await expect(page.getByRole("heading", { name: "Getting the bot's deck…" })).toBeVisible();

      const other = await context.newPage();
      await other.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent("Mountain deck")}`);
      await other.waitForURL(/\/game\//);
      expect(await other.evaluate(() => localStorage.getItem("phase-active-deck"))).toBe("Mountain deck");
      await other.close();

      // The team feed brings the bot's deck: the first tab's game starts now.
      await saveTeamDeck(page, "Late Bot", copies([60, "Swamp"]));
      await page.waitForURL(/\/game\//, { timeout: 30_000 });
      const hand = page.getByRole("dialog", { name: "Opening hand" });
      const first = page.getByRole("dialog", { name: "Who plays first" });
      await expect(hand.or(first)).toBeVisible({ timeout: 90_000 });
      if (await first.isVisible()) await first.getByRole("button", { name: "Play first" }).click();
      await expect(hand).toBeVisible();
      const cards = await hand.innerHTML();
      expect(cards).toContain("Forest");
      expect(cards).not.toContain("Mountain");
    } finally {
      await seat.context.close();
    }
  });

  /** The bot game's first prompt, past the play/draw choice. */
  async function reachOpeningHand(page: Page): Promise<void> {
    const hand = page.getByRole("dialog", { name: "Opening hand" });
    const first = page.getByRole("dialog", { name: "Who plays first" });
    await expect(hand.or(first)).toBeVisible({ timeout: 90_000 });
    if (await first.isVisible()) await first.getByRole("button", { name: "Play first" }).click();
    await expect(hand).toBeVisible();
  }

  /** ⋯ → Concede → "Concede this game", then wait for the result. */
  async function concede(page: Page): Promise<void> {
    await page.getByRole("button", { name: "Game menu" }).click();
    await page.getByRole("menuitem", { name: "Concede" }).click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Concede this game" }).click();
    await expect(page.getByRole("button", { name: "Play again" })).toBeVisible({ timeout: 30_000 });
  }

  const activeGame = (page: Page) =>
    page.evaluate(() => JSON.parse(localStorage.getItem("phase-active-game") ?? "null") as { id: string; difficulty: string; aiSeats?: Array<{ difficulty: string; deckId: string | null }> } | null);

  test("Play again keeps this game's bot when another tab started a bot game meanwhile", async ({ browser }) => {
    // Outside review 2026-12-16: the saved game is shared by every tab, so Play again took the
    // other tab's bot deck and difficulty.
    const seat = await openSeat(browser, copies([60, "Forest"]));
    try {
      const { page, context } = seat;
      await saveTeamDeck(page, "Swamp Bot", copies([60, "Swamp"]));
      await page.goto(`/start?vs=bot&match=bo1&deck=${encodeURIComponent(seat.deckName)}&bot=${encodeURIComponent("Swamp Bot")}`);
      await page.waitForURL(/\/game\//, { timeout: 30_000 });
      await reachOpeningHand(page);
      const mine = await activeGame(page);
      expect(mine?.aiSeats?.[0]?.deckId).toContain("Swamp Bot");

      const other = await context.newPage();
      await other.goto(`/start?vs=goldfish&match=bo1&deck=${encodeURIComponent(seat.deckName)}`);
      // This browser has the first tab's game in progress: start the new one anyway.
      await other.getByRole("button", { name: "Start the new game" }).click();
      await other.waitForURL(/\/game\//);
      await expect.poll(async () => (await activeGame(other))?.difficulty).not.toBe(mine?.difficulty);
      await other.close();

      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" }).click();
      await concede(page);
      const before = page.url();
      await page.getByRole("button", { name: "Play again" }).click();
      await page.waitForURL((url) => url.href !== before && /\/game\//.test(url.pathname));
      const next = await activeGame(page);
      expect(next?.id).not.toBe(mine?.id);
      expect(next?.difficulty).toBe(mine?.difficulty);
      // The save gains the dealt deck's name once the game has started.
      expect(next?.aiSeats).toHaveLength(1);
      expect(next?.aiSeats?.[0]).toMatchObject({ difficulty: mine?.aiSeats?.[0]?.difficulty, deckId: mine?.aiSeats?.[0]?.deckId });
      await reachOpeningHand(page);
    } finally {
      await seat.context.close();
    }
  });

  test("a conceded best-of-one isn't offered to go back to", async ({ browser }) => {
    // Outside review 2026-12-16: a finished game is never saved, so the save from before the
    // concession was offered as a game in progress.
    const seat = await openSeat(browser, copies([60, "Forest"]));
    try {
      const { page } = seat;
      await saveTeamDeck(page, "Swamp Bot", copies([60, "Swamp"]));
      await page.goto(`/start?vs=bot&match=bo1&deck=${encodeURIComponent(seat.deckName)}&bot=${encodeURIComponent("Swamp Bot")}`);
      await page.waitForURL(/\/game\//, { timeout: 30_000 });
      await reachOpeningHand(page);
      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" }).click();
      await concede(page);
      await page.goto("/start");
      await expect(page.getByRole("heading", { name: "You have a game in progress" })).toBeHidden();
      await expect(page.locator(".tt-start")).toBeVisible();
      await page.waitForTimeout(1_000);
      await expect(page.getByRole("heading", { name: "You have a game in progress" })).toBeHidden();
    } finally {
      await seat.context.close();
    }
  });
});
