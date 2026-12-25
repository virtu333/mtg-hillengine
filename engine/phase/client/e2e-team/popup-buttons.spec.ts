import { test } from "@playwright/test";

import { closeTable, expect, mainButton, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-21. An ordinary popup in a running game ("Takeback request
 * declined.") offered Retry, which reloaded the page and showed the other player
 * a disconnect, and Settings, which opened Phase's own settings dialog.
 */

const mountains = { main: copies([60, "Mountain"]) };

let server: RunningServer;
test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test("a declined takeback says so without offering Retry or Settings", async ({ browser }) => {
  const table = await sandboxGame(browser, server, mountains);
  const { page } = table.guest;
  try {
    await setPhase(table, "PreCombatMain", table.me);
    await expect(mainButton(page, "To combat")).toBeVisible();
    table.host.send({ type: "RequestTakeback" });
    await page.getByRole("button", { name: "Decline" }).click();
    const popup = page.locator(".fixed", { hasText: /takeback request declined/i }).last();
    await expect(popup).toBeVisible();
    await expect(popup.getByRole("button")).toHaveCount(0);
  } finally {
    await closeTable(table);
  }
});
