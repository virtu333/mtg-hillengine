import { test } from "@playwright/test";

import { closeTable, knownBug, create, doubleClickSlowly, expect, hostCasts, mainButton, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test.describe("passing priority", () => {
  test("a double-click on Resolve resolves one spell, not the next one too", async ({ browser }) => {
    // Outside review 2026-12-15: two passes 90 ms apart; the second passed on a
    // different spell that had just become the top of the stack.
    knownBug("Resolve's click guard only resets when its label changes (playing-cards thread)");
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      await setPhase(t, "PreCombatMain", host.player);
      await create(t, "Swamp", host.player, "Battlefield", 2);
      const [first, second] = await create(t, "Dark Ritual", host.player, "Hand", 2);
      await hostCasts(t, first);
      await hostCasts(t, second);
      expect(host.state!.stack).toHaveLength(2);
      // Ana resolves her stack hands-off, as a client's "resolve all" does: the
      // server passes for her, so Ben's table goes from one Resolve straight to the next.
      // Setting it passes her current priority too.
      await host.play({ type: "SetAutoPass", data: { mode: { type: "UntilStackEmpty" } } });
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      const resolve = mainButton(guest.page, "Resolve");
      await expect(resolve).toBeEnabled();
      await guest.page.waitForTimeout(500);
      await doubleClickSlowly(guest.page, resolve, 90);
      // One pass: the top Ritual resolves, the host passes again, and the
      // browser seat is asked about the first Ritual.
      await host.until("the second Ritual to resolve", () => host.state!.stack.length <= 1);
      await guest.page.waitForTimeout(1_500);
      expect(host.state!.stack).toHaveLength(1);
      expect(host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });
});
