import { test } from "@playwright/test";

import { choosePlayFirst, closeTable, raceSecondClick, expect, keepBoth, mulliganEntry, openTable } from "./harness/game";
import { copies } from "./harness/seat";
import { FakeWorkspace } from "./harness/workspace";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Island"]) };
const bo3Deck = { main: copies([60, "Island"]), sideboard: copies([15, "Island"]) };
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
      // The second click lands just after the new hand is on screen.
      // The opponent hasn't decided, so the browser seat's count stays in the pending list.
      await raceSecondClick(
        page,
        prompt.getByRole("button", { name: "Mulligan", exact: true }),
        async () => (mulliganEntry(t)?.mulligan_count ?? 0) >= 1 && (await page.getByRole("dialog", { name: "Mulligan to 6" }).isVisible()),
        second,
        '[role="dialog"][aria-label="Mulligan to 6"]',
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

  // Best of one: the game number stays 1 when the game ends. (A best-of-three already moves on to game 2.)
  test("the opponent concedes before this player keeps: no hand is filed", async ({ browser }) => {
    // Outside review 2026-12-16: the hand on screen was filed as "Kept 7" when the opponent
    // conceded during the opening.
    const workspace = new FakeWorkspace();
    const t = await openTable(browser, server, { hostDeck: deck, guestDeck: deck, match: "Bo1", workspace });
    try {
      await choosePlayFirst(t);
      const page = t.guest.page;
      await expect(page.getByRole("dialog", { name: "Opening hand" })).toBeVisible();
      t.host.send({ type: "Concede" });
      await t.host.until("the game's end", () => {
        const type = t.host.state?.waiting_for.type;
        return type === "GameOver" || type === "BetweenGamesSideboard";
      });
      await expect(page.getByRole("dialog", { name: "Opening hand" })).toBeHidden();
      // Long enough for a send the table would make on the next update.
      await page.waitForTimeout(2_000);
      expect(workspace.openingHands).toEqual([]);
    } finally {
      await closeTable(t);
    }
  });

  test("game 2's hand is filed while game 1's send hangs", async ({ browser }) => {
    // Outside review 2026-12-16: one send at a time for the whole match, with no time limit, so
    // a stuck game 1 send held up game 2's for good.
    const workspace = new FakeWorkspace();
    workspace.hangOpeningHands.add(1);
    const t = await openTable(browser, server, { hostDeck: bo3Deck, guestDeck: bo3Deck, match: "Bo3", workspace });
    try {
      await choosePlayFirst(t);
      await keepBoth(t);
      await expect.poll(() => workspace.openingHands.map((h) => h.game)).toEqual([1]);
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => t.host.state?.waiting_for.type === "BetweenGamesSideboard");
      const page = t.guest.page;
      await page.getByRole("button", { name: "Ready" }).click();
      await t.host.until("Ben's Ready", () => {
        const wf = t.host.state?.waiting_for;
        return wf?.type !== "BetweenGamesSideboard" || !(wf.data as { pending: Array<{ player: number }> }).pending.some((e) => e.player === t.me);
      });
      const choose = t.host.legal.find((a) => a.type === "ChoosePlayDraw");
      if (choose) await t.host.play(choose);
      const submit = t.host.legal.find((a) => a.type === "SubmitSideboard");
      if (submit) await t.host.play(submit);
      await t.host.until("game 2's opening", () => t.host.state?.waiting_for.type === "MulliganDecision");
      await keepBoth(t);
      await expect.poll(() => workspace.openingHands.some((h) => h.game === 2), { timeout: 10_000 }).toBe(true);
      expect(workspace.openingHands.find((h) => h.game === 2)).toMatchObject({ game: 2, bottom: [] });
    } finally {
      await closeTable(t);
    }
  });
});
