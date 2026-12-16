import { test } from "@playwright/test";

import { closeTable, create, expect, hostCasts, mainButton, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/**
 * The table's own Settings sheet (2026-12-15): one sheet with Play, Look and
 * Sound, in place of Phase's eight-tab dialog. Each row writes the stored value
 * the table already reads, so a choice holds across a reload.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("Settings opens the table's sheet, and its choices hold across a reload", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const page = t.guest.page;
    const open = async () => {
      await page.getByRole("button", { name: "Game menu" }).click();
      await page.getByRole("menuitem", { name: "Settings" }).click();
      return page.getByRole("dialog", { name: "Settings" });
    };

    const sheet = await open();
    await expect(sheet).toBeVisible();
    // Phase's dialog never opens on the team table.
    await expect(page.getByText("Tune gameplay, visuals, audio")).toHaveCount(0);
    await expect(sheet.getByText("Language")).toHaveCount(0);

    await sheet.getByRole("group", { name: "Motion" }).getByRole("button", { name: "Off" }).click();
    await sheet.getByRole("group", { name: "Card art" }).getByRole("button", { name: "Mine" }).click();
    await sheet.getByRole("group", { name: "Your turn to act" }).getByRole("button", { name: "Tab title" }).click();
    // The harness starts every seat at volume 0, so set something else.
    await sheet.getByRole("slider", { name: "Volume" }).fill("40");

    // Esc closes it; the game is still Ben's to play.
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);

    await page.reload();
    await page.getByRole("button", { name: "Game menu" }).waitFor();
    const again = await open();
    await expect(again.getByRole("group", { name: "Motion" }).getByRole("button", { name: "Off" })).toHaveAttribute("aria-pressed", "true");
    await expect(again.getByRole("group", { name: "Card art" }).getByRole("button", { name: "Mine" })).toHaveAttribute("aria-pressed", "true");
    await expect(again.getByRole("group", { name: "Your turn to act" }).getByRole("button", { name: "Tab title" })).toHaveAttribute("aria-pressed", "false");
    await expect(again.getByRole("slider", { name: "Volume" })).toHaveValue("40");

    // Stops opens the stops sheet in its place.
    await again.getByRole("button", { name: "Edit" }).click();
    await expect(again).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "Stops" })).toBeVisible();
  } finally {
    await closeTable(t);
  }
});

/** Ana casts two rituals on her own turn and passes: Ben has priority with both on the stack. */
async function twoSpellsForBen(t: Table): Promise<void> {
  const { host } = t;
  await setPhase(t, "PreCombatMain", host.player);
  await create(t, "Mountain", host.player, "Battlefield", 4);
  const [desperate] = await create(t, "Desperate Ritual", host.player, "Hand");
  const [pyretic] = await create(t, "Pyretic Ritual", host.player, "Hand");
  await hostCasts(t, desperate);
  await hostCasts(t, pyretic);
  await host.play({ type: "PassPriority" });
  await host.until("Ben's priority", () => host.waitingSeat() === t.me);
  expect(host.state!.stack).toHaveLength(2);
  await expect(mainButton(t.guest.page, "Resolve")).toBeEnabled();
}

test("with Settings open, game keys never act, even after a click on the sheet's background", async ({ browser }) => {
  // Release review 2026-12-16: a click on the Settings sheet away from its
  // buttons left focus on the page, and Space then passed priority behind it.
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await twoSpellsForBen(t);
    await page.waitForTimeout(900);
    await page.getByRole("button", { name: "Game menu" }).click();
    await page.getByRole("menuitem", { name: "Settings" }).click();
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet).toBeVisible();
    // The sheet's own padding: inside it, on no button.
    await sheet.click({ position: { x: 4, y: 4 } });
    await expect(sheet).toBeVisible();
    await page.keyboard.press(" ");
    await page.keyboard.down(" ");
    await page.waitForTimeout(800);
    await page.keyboard.up(" ");
    await page.keyboard.press("Enter");
    await page.keyboard.press("f");
    await page.waitForTimeout(1_000);
    expect(host.state!.stack).toHaveLength(2);
    expect(host.waitingSeat()).toBe(t.me);
    await expect(sheet).toBeVisible();
    await expect(page.getByRole("button", { name: /Resolving the stack/ })).toBeHidden();

    // Esc closes it, and Space passes again at the table.
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    await page.keyboard.press(" ");
    await host.until("one spell resolved", () => host.state!.stack.length < 2);
  } finally {
    await closeTable(t);
  }
});

test("Space or Enter on a focused game menu item opens it, and passes nothing", async ({ browser }) => {
  // Release review 2026-12-16: with spells on the stack, ⋯ then Tab to
  // Settings and Space passed priority; the menu stayed open and Settings
  // never opened.
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await twoSpellsForBen(t);
    await page.waitForTimeout(900);
    for (const key of [" ", "Enter"]) {
      await page.getByRole("button", { name: "Game menu" }).click();
      const item = page.getByRole("menuitem", { name: "Settings" });
      await item.focus();
      await page.keyboard.press(key);
      const sheet = page.getByRole("dialog", { name: "Settings" });
      await expect(sheet).toBeVisible();
      await expect(page.getByRole("menu")).toHaveCount(0);
      await page.waitForTimeout(1_000);
      expect(host.state!.stack).toHaveLength(2);
      expect(host.waitingSeat()).toBe(t.me);
      await page.keyboard.press("Escape");
      await expect(sheet).toHaveCount(0);
    }
  } finally {
    await closeTable(t);
  }
});

test("Space held while the game menu opens, then let go, passes nothing; the open menu blocks Space", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await twoSpellsForBen(t);
    await page.waitForTimeout(900);
    await page.keyboard.down(" ");
    await page.waitForTimeout(150);
    await page.getByRole("button", { name: "Game menu" }).click();
    await expect(page.getByRole("menu")).toBeVisible();
    await page.keyboard.up(" ");
    await page.waitForTimeout(1_000);
    expect(host.state!.stack).toHaveLength(2);
    expect(host.waitingSeat()).toBe(t.me);
    await expect(page.getByRole("button", { name: /Resolving the stack/ })).toBeHidden();

    // With the menu still open and focus on the page, Space does nothing either.
    await page.locator("body").evaluate((body) => { (document.activeElement as HTMLElement | null)?.blur(); body.focus(); });
    await page.keyboard.press(" ");
    await page.waitForTimeout(1_000);
    expect(host.state!.stack).toHaveLength(2);
    expect(host.waitingSeat()).toBe(t.me);
  } finally {
    await closeTable(t);
  }
});
