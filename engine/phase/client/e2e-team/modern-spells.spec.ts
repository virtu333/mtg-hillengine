import { test } from "@playwright/test";

import { browserPassesUntil, cardShowing, castFromHand, closeTable, create, expect, mainButton, pressPay, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Modern's spell turns: storm copies that each get their own target, a
 * cascade into Living End with creatures in both graveyards, and Solitude
 * evoked, then blinked by Ephemerate while its triggers wait on the stack.
 */

let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

function life(t: Table, player: number): number {
  return t.host.state!.players[player].life;
}

/** Ben casts `name` from his hand, pays with the main button and lets it resolve. */
async function castAndResolve(t: Table, name: string): Promise<void> {
  const { host, guest } = t;
  await castFromHand(guest.page, name);
  await pressPay(guest.page);
  await host.until(`${name} on the stack`, () => host.objectsNamed(name, "Stack").length === 1);
  await browserPassesUntil(t, `${name} resolved`, () => host.state!.stack.length === 0 && host.waitingSeat() === t.me);
}

test("Grapeshot's storm copies go where Ben sends each one", async ({ browser }) => {
  const t = await sandboxGame(browser, server, { main: copies([60, "Mountain"]) }, { format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    await create(t, "Mountain", t.me, "Battlefield", 4);
    const [memnite] = await create(t, "Memnite", host.player, "Battlefield");
    await create(t, "Desperate Ritual", t.me, "Hand");
    await create(t, "Pyretic Ritual", t.me, "Hand");
    await create(t, "Grapeshot", t.me, "Hand");
    await castAndResolve(t, "Desperate Ritual");
    await castAndResolve(t, "Pyretic Ritual");
    // The third spell this turn: Grapeshot, then two copies.
    await castFromHand(page, "Grapeshot");
    await page.waitForTimeout(600);
    await page.getByRole("button", { name: /Ana/ }).first().click();
    await pressPay(page);
    await host.until("Grapeshot on the stack", () => host.objectsNamed("Grapeshot", "Stack").length >= 1 && host.state!.waiting_for.type !== "ManaPayment");
    await page.waitForTimeout(500);
    for (let copy = 1; copy <= 2; copy++) {
      await browserPassesUntil(t, `the choice for copy ${copy}`, () => host.state!.waiting_for.type === "CopyRetarget");
      await page.waitForTimeout(700);
      // Damage can go to a creature or a player, and never to a land.
      const slots = (host.state!.waiting_for.data as { target_slots: Array<{ legal_alternatives: unknown[] }> }).target_slots;
      expect(slots[0].legal_alternatives).toHaveLength(2);
      expect(slots[0].legal_alternatives).toContainEqual({ Object: memnite });
      expect(slots[0].legal_alternatives).toContainEqual({ Player: t.me });
      const before = host.revision;
      if (copy === 1) await cardShowing(page, memnite).click();
      else await page.getByRole("button", { name: "Choose: You" }).click();
      await host.until("the copy's target", () => host.revision > before);
    }
    await host.until("the copies on the stack", () => host.state!.waiting_for.type === "Priority");
    await page.waitForTimeout(500);
    await browserPassesUntil(t, "Grapeshot and its copies resolved", () => host.state!.stack.length === 0);
    // One copy killed the 1/1, the other hit Ben, and the spell itself hit Ana.
    expect(host.objectsNamed("Memnite", "Graveyard").map((o) => o.id)).toEqual([memnite]);
    expect(life(t, t.me)).toBe(19);
    expect(life(t, host.player)).toBe(19);
  } finally {
    await closeTable(t);
  }
});

test("Violent Outburst cascades into Living End, which swaps both graveyards and boards", async ({ browser }) => {
  // The only card in the library that isn't a land is Living End.
  const t = await sandboxGame(browser, server, { main: copies([56, "Forest"], [4, "Living End"]) }, { format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    await create(t, "Mountain", t.me, "Battlefield", 1);
    await create(t, "Forest", t.me, "Battlefield", 2);
    const [mine] = await create(t, "Street Wraith", t.me, "Graveyard");
    const [hers] = await create(t, "Hill Giant", host.player, "Graveyard");
    const [herBoard] = await create(t, "Grizzly Bears", host.player, "Battlefield");
    await create(t, "Violent Outburst", t.me, "Hand");
    await castFromHand(page, "Violent Outburst");
    await pressPay(page);
    await host.until("Violent Outburst on the stack", () => host.objectsNamed("Violent Outburst", "Stack").length === 1);
    await browserPassesUntil(t, "the cascade offer", () => host.state!.waiting_for.type === "CastOffer");
    await page.waitForTimeout(700);
    await page.getByRole("dialog", { name: "Cast Living End?" }).getByRole("button", { name: /^Cast Living End/ }).click();
    await host.until("Living End on the stack", () => host.objectsNamed("Living End", "Stack").length === 1 && host.state!.waiting_for.type === "Priority");
    await page.waitForTimeout(500);
    // It resolves before the Outburst under it.
    await browserPassesUntil(t, "Living End resolved", () => host.state!.stack.length === 1 && host.waitingSeat() !== null && host.state!.waiting_for.type === "Priority");
    await page.waitForTimeout(500);
    expect(host.state!.objects[String(mine)].zone).toBe("Battlefield");
    expect(host.state!.objects[String(hers)].zone).toBe("Battlefield");
    expect(host.state!.objects[String(herBoard)].zone).toBe("Graveyard");
    await browserPassesUntil(t, "Violent Outburst resolved", () => host.state!.stack.length === 0);
    expect(host.objectsNamed("Living End", "Graveyard")).toHaveLength(1);
    await expect(cardShowing(page, mine)).toBeVisible();
    await expect(cardShowing(page, hers)).toBeVisible();
  } finally {
    await closeTable(t);
  }
});

test("Solitude evoked, then Ephemerate with its triggers on the stack: two creatures exiled and Solitude stays", async ({ browser }) => {
  const t = await sandboxGame(browser, server, { main: copies([60, "Plains"]) }, { format: "Modern" });
  try {
    const { host, guest } = t;
    const page = guest.page;
    await setPhase(t, "PreCombatMain", t.me);
    await create(t, "Plains", t.me, "Battlefield");
    const [bears] = await create(t, "Grizzly Bears", host.player, "Battlefield");
    const [giant] = await create(t, "Hill Giant", host.player, "Battlefield");
    await create(t, "Solitude", t.me, "Hand");
    await create(t, "Ephemerate", t.me, "Hand");
    await create(t, "Swords to Plowshares", t.me, "Hand");
    // Ben means to answer his own triggers, so nothing of his passes on its own this turn.
    await page.keyboard.press("f");
    await page.waitForTimeout(400);
    await castFromHand(page, "Solitude");
    const swords = page.getByRole("dialog").getByRole("button", { name: "Swords to Plowshares" }).first();
    const evoke = page.getByRole("button", { name: /Cast with Evoke/ });
    await expect(evoke.or(swords)).toBeVisible();
    await page.waitForTimeout(500);
    if (await evoke.isVisible()) await evoke.click();
    await expect(swords).toBeVisible();
    await page.waitForTimeout(500);
    await swords.click();
    await page.waitForTimeout(400);
    await page.getByRole("dialog").getByRole("button", { name: /Exile|Confirm/ }).last().click();
    await host.until("Solitude on the stack", () => host.objectsNamed("Solitude", "Stack").length === 1);
    await browserPassesUntil(t, "Solitude's triggers", () => host.objectsNamed("Solitude", "Battlefield").length === 1);
    const [solitude] = host.objectsNamed("Solitude", "Battlefield").map((o) => o.id);
    await page.waitForTimeout(700);
    for (let i = 0; i < 6 && !(host.state!.waiting_for.type === "Priority" && host.state!.stack.length === 2); i++) {
      const before = host.revision;
      if (host.state!.waiting_for.type === "OrderTriggers") {
        await page.getByRole("dialog", { name: "Order your triggers" }).getByRole("button", { name: "Confirm" }).click();
      } else {
        await cardShowing(page, bears).click();
      }
      await host.until("the next prompt", () => host.revision > before);
      await page.waitForTimeout(600);
    }
    expect(host.state!.stack).toHaveLength(2);

    await castFromHand(page, "Ephemerate");
    await page.waitForTimeout(600);
    if (!(await mainButton(page, "Pay").isVisible())) await cardShowing(page, solitude).click();
    await pressPay(page);
    await host.until("Ephemerate on the stack", () => host.objectsNamed("Ephemerate", "Stack").length === 1);
    await browserPassesUntil(t, "the new trigger's target", () => host.state!.waiting_for.type !== "Priority");
    await page.waitForTimeout(700);
    await cardShowing(page, giant).click();
    await host.until("the second exile on the stack", () => host.state!.waiting_for.type === "Priority");
    await page.waitForTimeout(500);
    await browserPassesUntil(t, "everything resolved", () => host.state!.stack.length === 0);
    expect(host.state!.objects[String(giant)].zone).toBe("Exile");
    expect(host.state!.objects[String(bears)].zone).toBe("Exile");
    expect(host.objectsNamed("Solitude", "Battlefield")).toHaveLength(1);
    // Each creature's power in life for its controller.
    expect(life(t, host.player)).toBe(25);
    // Rebound: Ephemerate waits in exile and is offered in Ben's next upkeep.
    expect(host.objectsNamed("Ephemerate", "Exile")).toHaveLength(1);
    await setPhase(t, "End", host.player);
    await browserPassesUntil(t, "the rebound offer", () => host.state!.active_player === t.me && host.state!.waiting_for.type !== "Priority");
    await expect(page.getByRole("dialog").filter({ hasText: "Ephemerate" }).getByRole("button", { name: "Yes" })).toBeVisible();
  } finally {
    await closeTable(t);
  }
});
