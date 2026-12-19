import { test } from "@playwright/test";

import { closeTable, expect, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (races). Ana passes and at once asks to take the
 * pass back. Ben's table passes his window by itself (he has no stop there),
 * and that pass reaches the server while the request is open, where every
 * action is refused. The table tries three times, all inside the vote, and
 * then gives up on that window for good. When the request is declined or
 * withdrawn the window is still Ben's, nothing passes it, and both players
 * wait for the other.
 */

const deck = { main: copies([60, "Mountain"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

const count = (t: Table, type: string) => t.host.seen.filter((seen) => seen === type).length;

/** Ana's first main phase, Ana holding priority, Ben waiting with the table's usual stops (none in her main phase). */
async function waitingOnAna(t: Table): Promise<void> {
  await setPhase(t, "PreCombatMain", t.host.player);
  await t.host.until("Ana's priority", () => t.host.mine());
  await expect(t.guest.page.getByRole("button", { name: "Waiting for Ana" })).toBeVisible();
  await t.guest.page.waitForTimeout(900);
}

test("control: Ana passes in her main phase and Ben's table passes his window by itself", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    await waitingOnAna(t);
    host.act({ type: "PassPriority" });
    await guest.page.waitForTimeout(4_000);
    expect(host.state!.phase).toBe("BeginCombat");
  } finally {
    await closeTable(t);
  }
});

for (const ending of ["Ben declines it", "Ana withdraws it"] as const) {
  test(`a takeback request that crosses Ben's automatic pass: after ${ending}, his table still passes that window`, async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await waitingOnAna(t);

      // Ana passes and asks for it back in the same breath; Ben's automatic pass arrives during the vote.
      host.act({ type: "PassPriority" });
      host.send({ type: "RequestTakeback" });
      await expect(page.getByRole("button", { name: "Approve", exact: true })).toBeVisible();
      expect(host.state!.phase).toBe("PreCombatMain");
      // Ben reads the request, as a person does.
      await page.waitForTimeout(2_500);
      if (ending === "Ben declines it") await page.getByRole("button", { name: "Decline", exact: true }).click();
      else host.send({ type: "CancelTakeback" });
      await host.until("the request to end", () => count(t, "TakebackResolved") === 1);
      await expect(page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);

      // The game is where it was before the request: Ana has passed, the window is Ben's, and he has no stop here.
      await page.waitForTimeout(4_000);
      const button = await page.locator("[data-main-button]").first().innerText().catch(() => "(no main button)");
      const notices = await page.locator('[role="alert"], [role="status"]').allInnerTexts().catch(() => []);
      console.log(`${test.info().title}: Ben's main button says "${button.replace(/\s+/g, " ")}"; notices: ${JSON.stringify(notices.map((n) => n.replace(/\s+/g, " ").slice(0, 120)))}`);
      await page.screenshot({ path: test.info().outputPath(`takeback-autopass-${ending === "Ben declines it" ? "declined" : "withdrawn"}.png`) });
      expect(
        `${host.state!.phase}, waiting on ${host.waitingSeat() === t.me ? "Ben" : "Ana"}`,
        "Ben's table stopped passing a window he has no stop in: the game waits on him until he passes it by hand",
      ).toBe("BeginCombat, waiting on Ana");
    } finally {
      await closeTable(t);
    }
  });
}
