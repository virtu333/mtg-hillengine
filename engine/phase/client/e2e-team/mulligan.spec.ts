import { test } from "@playwright/test";

import { choosePlayFirst, closeTable, knownBug, raceSecondClick, expect, mulliganEntry, openTable } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Island"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test.describe("opening hand", () => {
  for (const second of ["double-click", "quick click"] as const) test(`a ${second} on Mulligan takes one mulligan, not two`, async ({ browser }) => {
    // Outside review 2026-12-15: the second click of a double-click landed on
    // the replacement hand and mulliganed it too (six became five). PR 114's
    // guard drops a double-click's second press; a quick separate click (the
    // pointer moved a little) still went through.
    const t = await openTable(browser, server, { hostDeck: deck, guestDeck: deck });
    try {
      await choosePlayFirst(t);
      const page = t.guest.page;
      const prompt = page.getByRole("dialog", { name: "Opening hand" });
      await expect(prompt).toBeVisible();
      expect(mulliganEntry(t)?.mulligan_count).toBe(0);
      if (second === "quick click") knownBug("a quick second click carries onto the new hand (PR 131)");
      // The second click lands just after the new hand is on screen.
      // The opponent hasn't decided, so the browser seat's count stays in the pending list.
      await raceSecondClick(
        page,
        prompt.getByRole("button", { name: "Mulligan", exact: true }),
        async () => (mulliganEntry(t)?.mulligan_count ?? 0) >= 1 && (await page.getByRole("dialog", { name: "Mulligan to 6" }).isVisible()),
        second,
      );
      await page.waitForTimeout(1_500);
      expect(mulliganEntry(t)?.mulligan_count).toBe(1);
      await expect(page.getByRole("dialog", { name: "Mulligan to 6" })).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });

  test("Keep then the opponent's keep starts the game with seven cards", async ({ browser }) => {
    const t = await openTable(browser, server, { hostDeck: deck, guestDeck: deck });
    try {
      await choosePlayFirst(t);
      const page = t.guest.page;
      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" }).click();
      await t.host.play({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
      await t.host.until("the first turn", () => t.host.state?.waiting_for.type !== "MulliganDecision");
      expect(t.host.state!.players[t.me].hand.length).toBe(7);
    } finally {
      await closeTable(t);
    }
  });
});
