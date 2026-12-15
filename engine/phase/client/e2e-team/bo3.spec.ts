import { test, type Page } from "@playwright/test";

import { closeTable, create, expect, keepBoth, knownBug, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";
import { FakeWorkspace } from "./harness/workspace";

/*
 * Best of three between games: what game 1 leaves behind, the sideboarding
 * screen's notes, and concessions. Protocol seat (Ana) hosts; the browser
 * seat (Ben) is the player under test.
 */

const deck = { main: copies([60, "Forest"]), sideboard: copies([15, "Island"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

/** The table's ⋯ menu, Concede, then "Concede this game" in the dialog. */
async function concedeThisGame(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Game menu" }).click();
  await page.getByRole("menuitem", { name: "Concede" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Concede this game" }).click();
}

function sideboarding(t: Table): boolean {
  return t.host.state?.waiting_for.type === "BetweenGamesSideboard";
}

/** The host finishes its side of sideboarding: the play/draw choice if it has it, then its deck unchanged. */
async function hostBoards(t: Table, playFirst = true): Promise<void> {
  // Answer against a revision that already has Ben's Ready in it: the server
  // refuses sideboarding answers made before the other seat's change.
  await t.host.until("Ben's Ready", () => {
    const wf = t.host.state?.waiting_for;
    return wf?.type !== "BetweenGamesSideboard" || !(wf.data as { pending: Array<{ player: number }> }).pending.some((e) => e.player === t.me);
  });
  const choose = t.host.legal.find((a) => a.type === "ChoosePlayDraw" && (a.data as { play_first: boolean }).play_first === playFirst);
  if (choose) await t.host.play(choose);
  const submit = t.host.legal.find((a) => a.type === "SubmitSideboard");
  if (submit) await t.host.play(submit);
}

test.describe("between games", () => {
  test("game 1's permanents leave no outlines on game 2's first turn", async ({ browser }) => {
    // Outside review 2026-12-15: placeGhostSlots kept game 1's ids across the game change.
    const t = await sandboxGame(browser, server, deck, { match: "Bo3" });
    try {
      const page = t.guest.page;
      await setPhase(t, "PreCombatMain", t.host.player);
      await create(t, "Grizzly Bears", t.me, "Battlefield", 2);
      await create(t, "Hill Giant", t.host.player, "Battlefield");
      await expect(page.getByRole("button", { name: "Grizzly Bears" }).first()).toBeVisible();
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => sideboarding(t));
      await page.getByRole("button", { name: "Ready" }).click();
      await hostBoards(t);
      await t.host.until("game 2's opening", () => t.host.state?.waiting_for.type === "MulliganDecision");
      await keepBoth(t);
      knownBug("game 1 permanents drawn as empty outlines in game 2 (table mechanics fixes thread)");
      await expect(page.getByRole("button", { name: "Grizzly Bears" })).toHaveCount(0);
      // Nothing from game 1 is drawn, not even as an empty outline.
      await page.waitForTimeout(1_000);
      expect(await page.locator(".tt-ghost").count()).toBe(0);
    } finally {
      await closeTable(t);
    }
  });

  test("a note typed while sideboarding survives clicking Ready", async ({ browser }) => {
    // Outside review 2026-12-15: Ready remounts the notes box; its GET can answer
    // before the flushed PUT lands, and the box empties.
    const workspace = new FakeWorkspace();
    workspace.putDelayMs = 600;
    const t = await sandboxGame(browser, server, deck, { match: "Bo3", workspace });
    try {
      const page = t.guest.page;
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => sideboarding(t));
      const box = page.getByRole("textbox", { name: /Notes on game 1/ });
      await box.fill("Kept a two-lander on the draw");
      knownBug("Ready remounts the notes and the reload wipes the text (table mechanics fixes thread)");
      await page.getByRole("button", { name: "Ready" }).click();
      await page.waitForTimeout(1_500);
      await expect(page.getByRole("textbox", { name: /Notes on game 1/ })).toHaveValue("Kept a two-lander on the draw");
      expect(workspace.noteFor(1)?.note).toBe("Kept a two-lander on the draw");
    } finally {
      await closeTable(t);
    }
  });

  test("picking a loss reason before the saved note loads keeps the note", async ({ browser }) => {
    // Outside review 2026-12-15: reopening the notes and choosing a reason before
    // the GET answers sends an empty note over the saved one.
    const workspace = new FakeWorkspace();
    const t = await sandboxGame(browser, server, deck, { match: "Bo3", workspace });
    try {
      const page = t.guest.page;
      // Ben loses game 1 by conceding it from the table menu.
      await concedeThisGame(page);
      await t.host.until("sideboarding", () => sideboarding(t));
      await page.getByRole("textbox", { name: /Notes on game 1/ }).fill("Flooded out");
      await expect.poll(() => workspace.noteFor(1)?.note).toBe("Flooded out");
      // Ready then Change remounts the notes; with a slow workspace, answer at once.
      workspace.getDelayMs = 1_500;
      await page.getByRole("group", { name: "Play or draw" }).getByRole("button", { name: "Draw" }).click();
      await page.getByRole("button", { name: "Ready" }).click();
      await page.getByRole("button", { name: "Change" }).click();
      knownBug("a loss reason picked before the saved note loads erases it (table mechanics fixes thread)");
      await page.getByRole("group", { name: "Why you lost" }).getByRole("button", { name: "Mulligans and draws" }).click();
      await page.waitForTimeout(2_500);
      expect(workspace.noteFor(1)).toMatchObject({ note: "Flooded out", lossReason: "Mulligans and draws" });
    } finally {
      await closeTable(t);
    }
  });

  test("conceding the match during sideboarding: the result says so and notes go to game 1", async ({ browser }) => {
    // Outside review 2026-12-15: Ben lost game 1, Ana conceded the match while
    // boarding; the table said "won 1-0" and offered notes for a game 2 that never ran.
    const workspace = new FakeWorkspace();
    const t = await sandboxGame(browser, server, deck, { match: "Bo3", workspace });
    try {
      const page = t.guest.page;
      await concedeThisGame(page);
      await t.host.until("sideboarding", () => sideboarding(t));
      t.host.send({ type: "ConcedeMatch" });
      await expect(page.getByText(/You won the match/)).toBeVisible();
      await expect(page.getByText(/conceded/)).toBeVisible();
      await expect(page.getByText(/Notes on game 2/)).toHaveCount(0);
      await expect(page.getByRole("textbox", { name: /Notes on game 1/ })).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });

  test("conceding one game of three keeps the conceder at the table for sideboarding", async ({ browser }) => {
    // Launch smoke test bug 2 (fixed in PR 80): the conceder landed on Phase's home page.
    const t = await sandboxGame(browser, server, deck, { match: "Bo3" });
    try {
      const page = t.guest.page;
      await concedeThisGame(page);
      await t.host.until("sideboarding", () => sideboarding(t));
      // The loser gets the sideboarding screen and the play/draw choice.
      await expect(page.getByRole("dialog", { name: "Sideboarding for game 2" })).toBeVisible();
      await expect(page.getByRole("button", { name: "Choose play or draw" })).toBeVisible();
      expect(page.url()).toContain("/game/");
    } finally {
      await closeTable(t);
    }
  });
});
