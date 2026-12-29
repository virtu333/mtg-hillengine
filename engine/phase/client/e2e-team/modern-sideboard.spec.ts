import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, castFromHand, closeTable, create, expect, keepBoth, pressPay, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Cards taken from the sideboard during a game (Karn, the Great Creator and
 * Wish) are back in it for boarding (CR 100.4a, CR 400.11): the sideboarding
 * screen shows the lists the player registered, and game two starts from them.
 */

const deck = {
  main: copies([52, "Mountain"], [4, "Karn, the Great Creator"], [4, "Wish"]),
  sideboard: copies([1, "Tormod's Crypt"], [1, "Walking Ballista"], [1, "Grapeshot"], [12, "Island"]),
};
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** Ben's new Karn uses its −2 and asks what to take. */
async function karnAsks(t: Table): Promise<void> {
  const { host, guest } = t;
  const page = guest.page;
  const [karn] = await create(t, "Karn, the Great Creator", t.me, "Battlefield");
  await expect(cardShowing(page, karn)).toBeVisible();
  await page.waitForTimeout(800);
  await cardShowing(page, karn).click();
  const take = page.getByRole("button", { name: /artifact card you own from outside the game/ }).first();
  await expect(take).toBeVisible();
  await page.waitForTimeout(600);
  await take.click();
  await host.until("Karn's ability on the stack", () => host.state!.stack.length === 1);
  await browserPassesUntil(t, "Karn's choice", () => host.state!.waiting_for.type !== "Priority");
  await expect(page.getByRole("button", { name: "Confirm" })).toBeVisible();
  await page.waitForTimeout(700);
}

test("Karn and Wish take sideboard cards in game one, and boarding has them all back", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck, { hostDeck: { main: copies([60, "Mountain"]), sideboard: copies([15, "Island"]) }, match: "Bo3", format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    await create(t, "Mountain", t.me, "Battlefield", 5);
    await karnAsks(t);
    await page.getByRole("button", { name: /^Tormod's Crypt/ }).click();
    await page.getByRole("button", { name: "Confirm" }).click();
    await expect(page.locator(".tt-hand").getByRole("button", { name: "Tormod's Crypt", exact: true })).toBeVisible();
    await castFromHand(page, "Tormod's Crypt");
    await host.until("the Crypt on the stack", () => host.objectsNamed("Tormod's Crypt", "Stack").length === 1);
    await browserPassesUntil(t, "the Crypt in play", () => host.objectsNamed("Tormod's Crypt", "Battlefield").length === 1 && host.waitingSeat() === t.me);

    await create(t, "Wish", t.me, "Hand");
    await castFromHand(page, "Wish");
    await pressPay(page);
    await host.until("Wish on the stack", () => host.objectsNamed("Wish", "Stack").length === 1);
    await browserPassesUntil(t, "Wish resolved", () => host.objectsNamed("Wish", "Graveyard").length === 1 && host.waitingSeat() === t.me);
    await page.getByRole("button", { name: "Play from Sideboard", exact: true }).click();
    await page.waitForTimeout(600);
    // The Crypt is in the game now, so it isn't offered again.
    await expect(page.getByRole("button", { name: /^Tormod's Crypt/ })).toHaveCount(1);
    await page.getByRole("button", { name: /^Grapeshot/ }).click();
    await page.getByRole("button", { name: "Confirm" }).click();
    await expect(page.locator(".tt-hand").getByRole("button", { name: "Grapeshot", exact: true })).toBeVisible();

    host.send({ type: "Concede" });
    await host.until("sideboarding", () => host.state!.waiting_for.type === "BetweenGamesSideboard");
    const dialog = page.getByRole("dialog", { name: "Sideboarding for game 2" });
    await expect(dialog).toBeVisible();
    await page.waitForTimeout(600);
    const board = dialog.locator(".tt-sb-list");
    const main = dialog.locator(".tt-sb-piles");
    for (const name of ["Tormod's Crypt", "Walking Ballista", "Grapeshot"]) {
      await expect(board.getByRole("button", { name: `Bring in one ${name}` })).toBeVisible();
      await expect(main.getByRole("button", { name: `Move one ${name} to the sideboard` })).toHaveCount(0);
    }
    await expect(main.getByRole("button", { name: "Move one Karn, the Great Creator to the sideboard" })).toContainText("×4");
    await expect(main.getByRole("button", { name: "Move one Wish to the sideboard" })).toContainText("×4");
    // Ben boards the Crypt in for a Wish: Karn can't find it in game two.
    await main.getByRole("button", { name: "Move one Wish to the sideboard" }).click({ position: { x: 30, y: 10 } });
    await board.getByRole("button", { name: "Bring in one Tormod's Crypt" }).click();
    await dialog.getByRole("button", { name: "Ready" }).click();
    await host.until("Ben's Ready", () => {
      const wf = host.state!.waiting_for;
      return wf.type !== "BetweenGamesSideboard" || !(wf.data as { pending: Array<{ player: number }> }).pending.some((e) => e.player === t.me);
    });
    const choose = host.legal.find((a) => a.type === "ChoosePlayDraw");
    if (choose) await host.play(choose);
    const submit = host.legal.find((a) => a.type === "SubmitSideboard");
    if (submit) await host.play(submit);
    await host.until("game two's opening", () => host.state!.waiting_for.type === "MulliganDecision");
    await keepBoth(t);
    await setPhase(t, "PreCombatMain", t.me);
    await karnAsks(t);
    await expect(page.getByRole("button", { name: /^Walking Ballista/ })).toBeVisible();
    await expect(page.getByRole("dialog").getByRole("button", { name: /^Tormod's Crypt/ })).toHaveCount(0);
  } finally {
    await closeTable(t);
  }
});
