import { test } from "@playwright/test";

import { closeTable, expect, sandboxGame } from "./harness/game";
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
