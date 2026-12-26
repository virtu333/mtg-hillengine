import { test, type Page } from "@playwright/test";

import { closeTable, create, expect, keepBoth, sandboxGame, setPhase, type Table } from "./harness/game";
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
      await expect(page.getByRole("button", { name: "Grizzly Bears" })).toHaveCount(0);
      // Nothing from game 1 is drawn, not even as an empty outline.
      await page.waitForTimeout(1_000);
      expect(await page.locator(".tt-ghost").count()).toBe(0);
    } finally {
      await closeTable(t);
    }
  });

  test("a click moves one card across, and Ready sends the deck as it lies", async ({ browser }) => {
    const swaps = { main: copies([56, "Forest"], [3, "Bear Cub"], [1, "Opt"]), sideboard: copies([14, "Island"], [1, "Negate"]) };
    const t = await sandboxGame(browser, server, swaps, { match: "Bo3" });
    try {
      const page = t.guest.page;
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => sideboarding(t));
      const dialog = page.getByRole("dialog", { name: "Sideboarding for game 2" });
      const top = { position: { x: 30, y: 10 } };
      await dialog.getByRole("button", { name: "Move one Bear Cub to the sideboard" }).click(top);
      await dialog.getByRole("button", { name: "Move one Opt to the sideboard" }).click(top);
      await expect(dialog.getByRole("button", { name: "Add 2" })).toBeDisabled();
      await dialog.locator(".tt-sb-list").getByRole("button", { name: "Bring in one Negate" }).click();
      await dialog.locator(".tt-sb-list").getByRole("button", { name: "Bring in one Island" }).click();
      await expect(dialog.getByText("+2 −2")).toBeVisible();
      // A card taken out completely keeps its name under the pile, and comes back from there.
      const gone = dialog.locator(".tt-sb-piles").getByRole("button", { name: "Bring in one Opt" });
      await gone.click();
      await expect(gone).toHaveCount(0);
      await dialog.getByRole("button", { name: "Take out one Island" }).click();
      await expect(dialog.getByText("+1 −1")).toBeVisible();
      await dialog.getByRole("button", { name: "Ready" }).click();
      await expect(dialog.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
      // Once ready the screen is drawn again from the lists the server holds.
      const inDeck = (name: string) => dialog.locator(".tt-sb-piles").getByRole("button", { name: `Move one ${name} to the sideboard` });
      await expect(inDeck("Bear Cub")).toContainText("×2");
      await expect(inDeck("Opt")).toContainText("×1");
      await expect(inDeck("Negate")).toContainText("×1");
      await expect(inDeck("Island")).toHaveCount(0);
      await hostBoards(t);
      await t.host.until("game 2", () => !sideboarding(t));
      await expect(dialog).toHaveCount(0);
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
      await page.getByRole("button", { name: "Ready" }).click();
      await page.getByRole("button", { name: "Change" }).click();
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
      await expect(page.getByRole("dialog", { name: "Sideboarding for game 2" })).toBeVisible();
      expect(page.url()).toContain("/game/");
    } finally {
      await closeTable(t);
    }
  });

  test("the loser picks play or draw after sideboarding, before game 2 starts", async ({ browser }) => {
    // Dave 2026-12-17: the choice was a small toggle inside the sideboarding
    // screen and hard to find. It now comes after both players are ready, the
    // way game 1 asks who plays first.
    const t = await sandboxGame(browser, server, deck, { match: "Bo3" });
    try {
      const page = t.guest.page;
      await concedeThisGame(page);
      await t.host.until("sideboarding", () => sideboarding(t));
      const boarding = page.getByRole("dialog", { name: "Sideboarding for game 2" });
      await expect(boarding).toBeVisible();
      await expect(boarding.getByRole("button", { name: /draw/i })).toHaveCount(0);
      // Ready needs no play/draw choice first.
      await page.getByRole("button", { name: "Ready" }).click();
      await hostBoards(t);
      const ask = page.getByRole("dialog", { name: "Who plays first" });
      await expect(ask).toContainText("Game 2: play or draw?");
      await expect(boarding).toHaveCount(0);
      await ask.getByRole("button", { name: "Draw first" }).click();
      await t.host.until("game 2's opening", () => t.host.state?.waiting_for.type === "MulliganDecision");
      await expect(page.getByText("You're on the draw")).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });
});

/** A seat's deck lists as the host's (Ana's) server view has them. */
function poolOf(t: Table, player: number): { match_registered_main?: unknown[]; current_main?: unknown[] } | undefined {
  const pools = (t.host.state as unknown as { deck_pools?: Array<{ player: number; match_registered_main?: unknown[]; current_main?: unknown[] }> } | null)?.deck_pools;
  return pools?.find((p) => p.player === player);
}

test.describe("open decklists", () => {
  // Ana registers 4 Bear Cub and 3 Opt in her sideboard, then boards one Opt in for game 2.
  const anaDeck = {
    main: copies([56, "Forest"], [4, "Bear Cub"]),
    sideboard: copies([12, "Island"], [3, "Opt"]),
  };
  const anaSwap = {
    type: "SubmitSideboard",
    data: {
      main: [{ name: "Forest", count: 56 }, { name: "Bear Cub", count: 3 }, { name: "Opt", count: 1 }],
      sideboard: [{ name: "Island", count: 12 }, { name: "Opt", count: 2 }, { name: "Bear Cub", count: 1 }],
    },
  } as const;

  test("while sideboarding, Their list shows the opponent's game 1 lists, not their changes", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck, { hostDeck: anaDeck, match: "Bo3", decklists: "Open" });
    try {
      const page = t.guest.page;
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => sideboarding(t));
      // Ana boards first, so her changes exist before Ben looks.
      await t.host.play(anaSwap);
      await t.host.until("Ana's Ready", () => {
        const wf = t.host.state?.waiting_for;
        return wf?.type === "BetweenGamesSideboard" && !(wf.data as { pending: Array<{ player: number }> }).pending.some((e) => e.player === t.host.player);
      });
      const dialog = page.getByRole("dialog", { name: "Sideboarding for game 2" });
      await dialog.getByRole("button", { name: "Their list" }).click();
      const theirs = dialog.getByLabel(/game 1 list/);
      await expect(theirs.getByRole("img", { name: "4 Bear Cub" })).toBeVisible();
      await expect(theirs.getByRole("img", { name: "56 Forest" })).toBeVisible();
      await expect(theirs.getByRole("img", { name: /Opt$/ })).toHaveCount(0);
      await expect(theirs.locator(".tt-sb-right .tt-sb-h")).toContainText("15");
      await expect(theirs.locator(".tt-sb-row", { hasText: /^3/ })).toHaveCount(1);
      // The footer is still Ben's deck, and offers no reset while her list is up.
      await expect(dialog.getByText(/^Your deck · 60 cards/)).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Reset to game 1" })).toHaveCount(0);
      // Back to Ben's own deck: his board and Ready are where he left them.
      await dialog.getByRole("button", { name: "Their list" }).click();
      await expect(theirs).toHaveCount(0);
      await expect(dialog.locator(".tt-sb-right .tt-sb-h")).toContainText("Sideboard15");
      // Ana's seat gets Ben's game 1 main deck from the server, and never his working list.
      expect(poolOf(t, t.me)?.match_registered_main?.length).toBeGreaterThan(0);
      expect(poolOf(t, t.me)?.current_main ?? []).toHaveLength(0);
      await page.getByRole("button", { name: "Ready" }).click();
      await t.host.until("game 2's opening", () => t.host.state?.waiting_for.type !== "BetweenGamesSideboard");
    } finally {
      await closeTable(t);
    }
  });

  test("closed lists offer no look at the opponent's list", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck, { hostDeck: anaDeck, match: "Bo3" });
    try {
      const page = t.guest.page;
      t.host.send({ type: "Concede" });
      await t.host.until("sideboarding", () => sideboarding(t));
      const dialog = page.getByRole("dialog", { name: "Sideboarding for game 2" });
      await expect(dialog.getByRole("button", { name: "Ready" })).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Their list" })).toHaveCount(0);
      // Nor does what the server sends either seat carry the other's list.
      expect(poolOf(t, t.host.player)?.match_registered_main?.length, "Ana's own lists arrive").toBeGreaterThan(0);
      expect(poolOf(t, t.me)?.match_registered_main ?? []).toHaveLength(0);
    } finally {
      await closeTable(t);
    }
  });
});
