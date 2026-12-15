import { test } from "@playwright/test";

import { closeTable, knownBug, create, raceSecondClick, expect, hostCasts, mainButton, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

test.describe("passing priority", () => {
  for (const second of ["double-click", "quick click"] as const) test(`a ${second} on Resolve resolves one spell, not the next one too`, async ({ browser }) => {
    // Outside review 2026-12-15: two passes 90 ms apart; the second passed on a
    // different spell that had just become the top of the stack.
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      await setPhase(t, "PreCombatMain", host.player);
      // Two different spells, so Ben's stack column shows which one is on top.
      await create(t, "Mountain", host.player, "Battlefield", 4);
      const [desperate] = await create(t, "Desperate Ritual", host.player, "Hand");
      const [pyretic] = await create(t, "Pyretic Ritual", host.player, "Hand");
      await hostCasts(t, desperate);
      await hostCasts(t, pyretic);
      expect(host.state!.stack).toHaveLength(2);
      // Ana resolves her stack hands-off, as a client's "resolve all" does: the
      // server passes for her, so Ben's table goes from one Resolve straight to the next.
      // Setting it passes her current priority too.
      await host.play({ type: "SetAutoPass", data: { mode: { type: "UntilStackEmpty" } } });
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      const resolve = mainButton(guest.page, "Resolve");
      await expect(resolve).toBeEnabled();
      await guest.page.waitForTimeout(500);
      if (second === "quick click") knownBug("Resolve's click guard only resets when its label changes (PR 134)");
      // One pass: Pyretic Ritual resolves, Ana passes again, and Ben is asked
      // about Desperate Ritual. The second click lands just after that.
      await raceSecondClick(
        guest.page,
        resolve,
        async () => {
          if (host.state!.stack.length !== 1 || host.waitingSeat() !== t.me) return false;
          const shown = await guest.page.getByLabel("Stack").innerText();
          return !shown.includes("Pyretic Ritual") && shown.includes("Desperate Ritual");
        },
        second,
      );
      await guest.page.waitForTimeout(1_500);
      expect(host.state!.stack).toHaveLength(1);
      expect(host.waitingSeat()).toBe(t.me);
    } finally {
      await closeTable(t);
    }
  });
});
