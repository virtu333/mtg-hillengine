import { test } from "@playwright/test";

import { choosePlayFirst, closeTable, raceSecondClick, expect, keepBoth, openTable } from "./harness/game";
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
      // The second click lands just after the new hand is on screen.
      // The host can't see Ben's count while it is still deciding (the server
      // hides another seat's opening), so the browser's own prompt is the measure.
      await raceSecondClick(
        page,
        prompt.getByRole("button", { name: "Mulligan", exact: true }),
        async () => page.getByRole("dialog", { name: "Mulligan to 6" }).isVisible(),
        second,
        '[role="dialog"][aria-label="Mulligan to 6"]',
      );
      await page.waitForTimeout(1_500);
      await expect(page.getByRole("dialog", { name: "Mulligan to 6" })).toBeVisible();
      await expect(page.getByRole("dialog", { name: "Mulligan to 5" })).toHaveCount(0);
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

  test("the opponent's mulligans stay hidden until this player keeps: hand, backs and library", async ({ browser }) => {
    // Outside playtest review 2026-12-17: before deciding, the player saw the
    // opponent at 5 cards in hand and 55 in library, so they knew the opponent
    // had gone to five.
    const t = await openTable(browser, server, { hostDeck: deck, guestDeck: deck });
    try {
      await choosePlayFirst(t);
      const page = t.guest.page;
      await expect(page.getByRole("dialog", { name: "Opening hand" })).toBeVisible();
      const hostEntry = () => {
        const wf = t.host.state?.waiting_for;
        if (wf?.type !== "MulliganDecision") return undefined;
        return (wf.data as { pending: Array<{ player: number; mulligan_count: number; phase: { type: string } }> }).pending.find((e) => e.player === t.host.player);
      };
      // Ana mulligans twice, keeps, and puts two cards on the bottom.
      for (const n of [1, 2]) {
        await t.host.play({ type: "MulliganDecision", data: { choice: { type: "Mulligan" } } });
        await t.host.until(`Ana's mulligan ${n}`, () => hostEntry()?.mulligan_count === n);
      }
      await t.host.play({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
      await t.host.until("Ana's bottom step", () => hostEntry()?.phase.type === "BottomCards");
      const hand = t.host.state!.players[t.host.player].hand;
      await t.host.play({ type: "SelectCards", data: { cards: hand.slice(0, 2) } });
      await t.host.until("Ana kept five", () => t.host.state!.players[t.host.player].hand.length === 5);
      await page.waitForTimeout(1_000);

      // Ben, still deciding, sees a full seven and the cards bottomed as still in hand.
      await expect(page.getByRole("dialog", { name: "Opening hand" })).toBeVisible();
      await expect(page.getByText("Hand 7", { exact: true })).toBeVisible();
      await expect(page.getByText("Hand 5", { exact: true })).toHaveCount(0);
      await expect(page.locator(`[data-motion-anchor="hand:${t.host.player}"] .tt-back`)).toHaveCount(7);
      await expect(page.getByRole("button", { name: /^Ana.s library, 53 cards/ })).toBeVisible();
      await expect(page.getByRole("button", { name: /^Ana.s library, 55 cards/ })).toHaveCount(0);
      // Nor does the library viewer (the engine's view says 53) or the read panel give it away.
      // The opening prompt covers the pile; a keyboard press would still reach it.
      await page.getByRole("button", { name: /^Ana.s library/ }).dispatchEvent("click");
      await expect(page.getByRole("button", { name: "Close Library (53)" }).first()).toBeVisible();
      await expect(page.getByText(/\b55\b/)).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(page.getByRole("button", { name: "Close Library (53)" })).toHaveCount(0);
      await expect(page.getByRole("button", { name: "Read their hand" })).toHaveCount(0);

      // Once Ben keeps, the real counts show.
      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Keep" }).click();
      await t.host.until("the first turn", () => t.host.state?.waiting_for.type !== "MulliganDecision");
      await expect(page.getByText("Hand 5", { exact: true })).toBeVisible();
      await expect(page.locator(`[data-motion-anchor="hand:${t.host.player}"] .tt-back`)).toHaveCount(5);
      await expect(page.getByRole("button", { name: /^Ana.s library, 55 cards/ })).toBeVisible();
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

  test("mulligan notes: one box through every screen of the opening, kept while typing after it, and the sevens thrown back after the game", async ({ browser }) => {
    // Dave 2026-12-17: "when you mull you cant add notes ... it should record what i mulled".
    // Fresh review 2026-12-17: a screen the opponent's choice changed took the box away mid-word,
    // and the rest of the typing reached the table's shortcuts (Space passes priority).
    const workspace = new FakeWorkspace();
    const t = await openTable(browser, server, { hostDeck: deck, guestDeck: deck, match: "Bo1", workspace });
    try {
      await choosePlayFirst(t);
      const page = t.guest.page;
      const box = page.getByRole("textbox", { name: "Mulligan notes" });
      await page.getByRole("button", { name: "Add mulligan notes" }).click();
      await expect(box).toBeFocused();
      await box.pressSequentially("Seven Islands.");
      await page.getByRole("dialog", { name: "Opening hand" }).getByRole("button", { name: "Mulligan", exact: true }).click();

      // The next seven: the same box, its text kept.
      const six = page.getByRole("dialog", { name: "Mulligan to 6" });
      await expect(six).toBeVisible();
      await expect(box).toHaveValue("Seven Islands.");
      // A click within 400 ms of a new prompt (PROMPT_SETTLE_MS) is dropped as carried over.
      await page.waitForTimeout(500);
      await six.getByRole("button", { name: "Keep", exact: true }).click();

      // The bottom step: still there.
      const bottom = page.getByRole("dialog", { name: "Put 1 on the bottom" });
      await expect(bottom).toBeVisible();
      await expect(box).toHaveValue("Seven Islands.");
      await page.waitForTimeout(500);
      await bottom.locator(".tt-dig-card").first().click();
      await bottom.getByRole("button", { name: "Done", exact: true }).click();

      // The wait for Ana: type, and Ana keeps mid-word. (The pass button says "Waiting for Ana" too.)
      const waiting = page.locator(".tt-dig-title", { hasText: /^Waiting for / });
      await expect(waiting).toBeVisible();
      await box.click();
      await box.press("End");
      await box.pressSequentially(" Six, one on the bottom");
      await t.host.play({ type: "MulliganDecision", data: { choice: { type: "Keep" } } });
      await t.host.until("the first turn", () => t.host.state?.waiting_for.type !== "MulliganDecision");
      await expect(waiting).toBeHidden();
      // Play has begun; the box stays while Ben types, and every key (spaces too) lands in it.
      await expect(box).toBeFocused();
      await page.keyboard.type(" and done.  ");
      await expect(box).toHaveValue("Seven Islands. Six, one on the bottom and done.  ");
      await box.press("Escape");
      await expect(box).toBeHidden();
      await expect
        .poll(() => [...(workspace.handRows.values())][0]?.get(1)?.note)
        .toBe("Seven Islands. Six, one on the bottom and done.  ");

      // After the game: the seven thrown back, above the kept six.
      t.host.send({ type: "Concede" });
      const hand = page.getByRole("group", { name: "Opening hand" });
      await expect(hand).toBeVisible();
      await expect(hand).toContainText("Kept 6 after a mulligan");
      await expect(hand.getByLabel("Mulligan 1")).toContainText("Mulliganed");
      await expect(hand.getByLabel("Kept hand")).toBeVisible();
      await expect(hand.getByRole("textbox", { name: "Mulligan notes" })).toHaveValue("Seven Islands. Six, one on the bottom and done.  ");
    } finally {
      await closeTable(t);
    }
  });
});
