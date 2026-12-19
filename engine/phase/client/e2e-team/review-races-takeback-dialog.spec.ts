import { test, type Page } from "@playwright/test";

import { closeTable, expect, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (races, RC-02). The opponent's takeback request opens a
 * dialog over the whole table the moment it arrives, and its buttons answer
 * at once: there is no settle wait like the one every other new prompt on the
 * table has (PROMPT_SETTLE_MS). A click Ben was already making on the table
 * lands on the dialog instead: on Approve it rewinds the game for a request he
 * never read, anywhere else (the backdrop) it declines it for him.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** A click this soon after the dialog shows was on its way before it could be read. */
const CARRIED_OVER_MS = 300;

const count = (t: Table, type: string) => t.host.seen.filter((seen) => seen === type).length;
const anasLands = (t: Table) => t.host.objectsNamed("Mountain", "Battlefield").filter((o) => o.controller === t.host.player).length;

/** Ana's first main phase, a land played, Ana holding priority and Ben waiting. */
async function anaPlayedALand(t: Table): Promise<void> {
  const { host, guest } = t;
  await setPhase(t, "PreCombatMain", host.player);
  await host.until("Ana's priority", () => host.mine());
  const land = host.legal.find((a) => a.type === "PlayLand");
  if (!land) throw new Error("Ana has no land to play");
  await host.play(land);
  await host.until("Ana's land", () => anasLands(t) === 1 && host.mine());
  await expect(guest.page.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
  await guest.page.waitForTimeout(900);
}

/** The page notes when the request dialog shows and when the pointer is let go. */
async function watchForTheDialog(page: Page): Promise<void> {
  await page.evaluate(() => {
    const race = { shownAt: null as number | null, presses: [] as number[] };
    (window as unknown as { __takeback: typeof race }).__takeback = race;
    const showing = () => Array.from(document.querySelectorAll('[role="dialog"] button')).some((b) => b.textContent?.trim() === "Approve");
    if (showing()) throw new Error("the request dialog is already on screen");
    const observer = new MutationObserver(() => {
      if (race.shownAt === null && showing()) {
        race.shownAt = performance.now();
        observer.disconnect();
      }
    });
    observer.observe(document.body, { subtree: true, childList: true });
    window.addEventListener("pointerup", () => race.presses.push(performance.now()), true);
    window.addEventListener("keydown", () => race.presses.push(performance.now()), true);
  });
}

/** Click at (x, y) as soon as the dialog is on screen; the test is skipped when that was not soon enough to stage the race. */
async function clickAsTheDialogShows(page: Page, x: number, y: number): Promise<void> {
  await page.waitForFunction(() => (window as unknown as { __takeback: { shownAt: number | null } }).__takeback.shownAt !== null);
  await page.mouse.down();
  await page.mouse.up();
  const race = await page.evaluate(() => (window as unknown as { __takeback: { shownAt: number; presses: number[] } }).__takeback);
  if (race.presses.length < 1) throw new Error("the page did not see the click");
  const gap = Math.round(race.presses[0] - race.shownAt);
  console.log(`${test.info().title}: click at ${Math.round(x)},${Math.round(y)} came ${gap} ms after the dialog showed`);
  test.skip(gap >= CARRIED_OVER_MS, `the click came ${gap} ms after the dialog, too late to count as carried over`);
}

test("a click already on its way when a takeback request pops up does not approve it", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await anaPlayedALand(t);

    // Where Approve sits (the dialog is always in the middle of the table): Ana asks once, Ben declines.
    host.send({ type: "RequestTakeback" });
    const approve = page.getByRole("button", { name: "Approve", exact: true });
    await expect(approve).toBeVisible();
    await page.waitForTimeout(600);
    const box = (await approve.boundingBox())!;
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await page.getByRole("button", { name: "Decline", exact: true }).click();
    await host.until("the first request declined", () => count(t, "TakebackResolved") === 1);
    await expect(approve).toHaveCount(0);
    expect(anasLands(t)).toBe(1);
    await page.waitForTimeout(900);

    // Ben's pointer is over that part of the table and he clicks just as Ana asks again.
    await page.mouse.move(x, y);
    await watchForTheDialog(page);
    host.send({ type: "RequestTakeback" });
    await clickAsTheDialogShows(page, x, y);
    await page.waitForTimeout(1_000);

    // Ben read nothing and chose nothing: the request still waits for him, and Ana's land is where it was.
    expect(anasLands(t), "the click approved the takeback: Ana's land went back to her hand").toBe(1);
    expect(count(t, "TakebackResolved"), "the request was answered by the carried-over click").toBe(1);
    await expect(approve).toBeVisible();
  } finally {
    await closeTable(t);
  }
});

test("a click on the table as a takeback request pops up does not decline it", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await anaPlayedALand(t);

    // Ben is about to click a card in his hand (to look at it, or pick it up).
    const card = page.locator(".tt-hand [data-object-id]").first();
    const box = (await card.boundingBox())!;
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await page.mouse.move(x, y);
    await watchForTheDialog(page);
    host.send({ type: "RequestTakeback" });
    await clickAsTheDialogShows(page, x, y);
    await page.waitForTimeout(1_000);

    expect(count(t, "TakebackResolved"), "the click declined the request before Ben could read it").toBe(0);
    await expect(page.getByRole("button", { name: "Approve", exact: true })).toBeVisible();
  } finally {
    await closeTable(t);
  }
});

// The dialog takes the keyboard as it opens (focus goes to Decline), so the key Ben was pressing for the game answers it.
for (const key of [" ", "Enter"] as const) {
  test(`${key === " " ? "Space" : "Enter"} pressed for the game as a takeback request pops up does not answer it`, async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await anaPlayedALand(t);

      await watchForTheDialog(page);
      host.send({ type: "RequestTakeback" });
      // The dialog is up and has taken the keyboard (a few ms after it shows).
      await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "Decline");
      await page.keyboard.press(key);
      const race = await page.evaluate(() => (window as unknown as { __takeback: { shownAt: number; presses: number[] } }).__takeback);
      const gap = Math.round(race.presses[0] - race.shownAt);
      console.log(`${test.info().title}: the key came ${gap} ms after the dialog showed`);
      test.skip(gap >= CARRIED_OVER_MS, `the key came ${gap} ms after the dialog, too late to count as carried over`);
      await page.waitForTimeout(1_000);

      expect(count(t, "TakebackResolved"), "the key press answered the request before Ben could read it").toBe(0);
      await expect(page.getByRole("button", { name: "Approve", exact: true })).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });
}
