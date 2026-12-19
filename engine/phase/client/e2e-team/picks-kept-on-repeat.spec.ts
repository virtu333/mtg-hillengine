import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, closeTable, create, expect, hostCasts, mainButton, sandboxGame, setPhase } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Review 2026-12-18 (races, RC-01). A block takes two clicks: the blocker,
 * then the attacker. Between them the table used to drop the picked blocker
 * whenever the blockers prompt was published again, and it is published again
 * every time the opponent changes something of their own that is not a play:
 * the order of their hand, their stops. Ben's second click then did nothing,
 * and the main button, which said "Cancel", said "No blocks". The same
 * republishing cleared the cards picked so far in a pick-several choice on
 * the battlefield and the order given to triggers. Picks are now kept while
 * the prompt's content is the same.
 */

const deck = { main: copies([60, "Plains"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

for (const change of ["moves a card in her hand", "changes her stops"] as const) {
  test(`a blocker Ben has picked stays picked when Ana ${change}`, async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", host.player);
      const [attacker] = await create(t, "Grizzly Bears", host.player, "Battlefield");
      await host.debug({ type: "SetSummoningSickness", data: { object_id: attacker, sick: false } });
      const [guard] = await create(t, "Palace Guard", t.me, "Battlefield");
      await host.play({ type: "PassPriority" });
      await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
      const target = (host.state!.waiting_for.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
      await host.play({ type: "DeclareAttackers", data: { attacks: [[attacker, target]], bands: [] } });
      await browserPassesUntil(t, "declare blockers", () => host.state?.waiting_for.type === "DeclareBlockers");

      // First click: the blocker. The button now takes the pick back.
      await cardShowing(page, guard).click();
      await expect(mainButton(page, "Cancel")).toBeVisible();

      // Ana, waiting for the blocks, changes something of her own.
      const before = host.revision;
      if (change === "moves a card in her hand") {
        const hand = (host.state!.players as Array<{ id: number; hand: number[] }>).find((p) => p.id === host.player)!.hand;
        host.act({ type: "ReorderHand", data: { order: [...hand].reverse() } });
      } else {
        host.act({ type: "SetPhaseStops", data: { stops: [{ phase: "End", scope: "AllTurns" }] } });
      }
      await host.until("Ana's change", () => host.revision > before);
      expect(host.rejected).toHaveLength(0);
      expect(host.state!.waiting_for.type).toBe("DeclareBlockers");
      await page.waitForTimeout(450);

      // Second click: the attacker. The block is made.
      await cardShowing(page, attacker).click();
      await expect(mainButton(page, "No blocks"), "the picked blocker was dropped: the button offers no blocks").toHaveCount(0);
      await expect(mainButton(page, "Block")).toBeVisible();
    } finally {
      await closeTable(t);
    }
  });
}

/** [blocker, attacker] pairs from the engine's combat state (blocker_to_attacker). */
function blocksOf(combat: unknown): Array<[number, number]> {
  const map = (combat as { blocker_to_attacker?: unknown } | undefined)?.blocker_to_attacker ?? {};
  const entries: Array<[unknown, unknown]> = Array.isArray(map) ? (map as Array<[unknown, unknown]>) : Object.entries(map as Record<string, unknown>);
  return entries.flatMap(([blocker, attackers]) => (attackers as number[]).map((a): [number, number] => [Number(blocker), Number(a)]));
}

test("blocker, attacker, Enter: the block Ben clicked is the block that is declared, though Ana set a stop meanwhile", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", host.player);
    const [attacker] = await create(t, "Grizzly Bears", host.player, "Battlefield");
    await host.debug({ type: "SetSummoningSickness", data: { object_id: attacker, sick: false } });
    const [guard] = await create(t, "Palace Guard", t.me, "Battlefield");
    await host.play({ type: "PassPriority" });
    await browserPassesUntil(t, "declare attackers", () => host.state?.waiting_for.type === "DeclareAttackers");
    const target = (host.state!.waiting_for.data as { valid_attack_targets: unknown[] }).valid_attack_targets[0];
    await host.play({ type: "DeclareAttackers", data: { attacks: [[attacker, target]], bands: [] } });
    await browserPassesUntil(t, "declare blockers", () => host.state?.waiting_for.type === "DeclareBlockers");
    await page.waitForTimeout(900);

    await cardShowing(page, guard).click();
    await expect(mainButton(page, "Cancel")).toBeVisible();
    const before = host.revision;
    // What Ana's table sends when she marks a step on the step bar or in the Stops sheet.
    host.act({ type: "SetPhaseStops", data: { stops: [{ phase: "End", scope: "AllTurns" }] } });
    await host.until("Ana's stop", () => host.revision > before);
    // A person's pace: the attacker 600 ms after the blocker, Enter 900 ms after that.
    await page.waitForTimeout(600);
    await cardShowing(page, attacker).click();
    await page.waitForTimeout(900);
    await page.keyboard.press("Enter");
    await host.until("the blocks to be declared", () => host.state?.waiting_for.type !== "DeclareBlockers", 5_000).catch(() => undefined);

    expect(host.state!.waiting_for.type, "Enter declared something").not.toBe("DeclareBlockers");
    expect(blocksOf(host.state!.combat), "Ben's Enter declared no blocks: the block he clicked was lost").toEqual([[guard, attacker]]);
  } finally {
    await closeTable(t);
  }
});

test("a creature Ben has picked to sacrifice stays picked when Ana moves a card in her hand", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", host.player);
    await create(t, "Swamp", host.player, "Battlefield", 4);
    const [barter] = await create(t, "Barter in Blood", host.player, "Hand");
    const [bears] = await create(t, "Grizzly Bears", t.me, "Battlefield");
    await create(t, "Palace Guard", t.me, "Battlefield");
    await create(t, "Llanowar Elves", t.me, "Battlefield");
    await hostCasts(t, barter);
    await host.play({ type: "PassPriority" });
    // Ben lets it resolve: each player sacrifices two creatures, and he has three.
    await browserPassesUntil(t, "Ben's sacrifice choice", () => host.state?.waiting_for.type === "EffectZoneChoice" && host.waitingSeat() === t.me);
    await page.waitForTimeout(900);

    await cardShowing(page, bears).click();
    await expect(page.locator(".tt-pick")).toHaveCount(1);
    const before = host.revision;
    const hand = (host.state!.players as Array<{ id: number; hand: number[] }>).find((p) => p.id === host.player)!.hand;
    host.act({ type: "ReorderHand", data: { order: [...hand].reverse() } });
    await host.until("Ana's hand reordered", () => host.revision > before);
    expect(host.state!.waiting_for.type).toBe("EffectZoneChoice");
    await page.waitForTimeout(600);

    expect(await page.locator(".tt-pick").count(), "Ben's first pick was cleared").toBe(1);
  } finally {
    await closeTable(t);
  }
});

test("the order Ben has given his triggers stays when Ana moves a card in her hand", async ({ browser }) => {
  const t = await sandboxGame(browser, server, deck);
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", host.player);
    await create(t, "Forest", host.player, "Battlefield", 2);
    const [bears] = await create(t, "Grizzly Bears", host.player, "Hand");
    await create(t, "Soul's Attendant", t.me, "Battlefield");
    await create(t, "Suture Priest", t.me, "Battlefield");
    await hostCasts(t, bears);
    await host.play({ type: "PassPriority" });
    // Ben lets the Bears resolve: both of his creatures trigger, and he orders them.
    await browserPassesUntil(t, "Ben's trigger order", () => host.state?.waiting_for.type === "OrderTriggers" && host.waitingSeat() === t.me);
    const rows = page.locator("ol > li");
    await expect(rows).toHaveCount(2);
    const names = async () => (await rows.locator(".font-semibold").allInnerTexts()).map((name) => name.trim());
    const dealt = await names();
    await page.waitForTimeout(600);
    await page.getByRole("button", { name: "Move down" }).first().click();
    const arranged = await names();
    expect(arranged).toEqual([dealt[1], dealt[0]]);

    const before = host.revision;
    const hand = (host.state!.players as Array<{ id: number; hand: number[] }>).find((p) => p.id === host.player)!.hand;
    host.act({ type: "ReorderHand", data: { order: [...hand].reverse() } });
    await host.until("Ana's hand reordered", () => host.revision > before);
    expect(host.state!.waiting_for.type).toBe("OrderTriggers");
    await page.waitForTimeout(600);

    expect(await names(), "Ben's order was put back to the default").toEqual(arranged);
  } finally {
    await closeTable(t);
  }
});
