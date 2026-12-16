import { test, type Page } from "@playwright/test";

import { cardShowing, closeTable, create, expect, mainButton, sandboxGame, setPhase, type Table } from "./harness/game";
import { copies, type GameState, type Received } from "./harness/seat";
import { startServer, type RunningServer } from "./harness/server";

/*
 * Dave, 2026-12-15: "the opponent doesn't see it tap and action until
 * finalized". In matches between people the opponent is shown the board as it
 * was before a cast until the spell is on the stack; a cast the player backs
 * out of is never seen. Ben casts in the browser; Ana's socket records every
 * snapshot the server sends her.
 */

const deck = { main: copies([60, "Swamp"]) };
let server: RunningServer;

test.beforeAll(async () => { server = await startServer(); });
test.afterAll(async () => { await server?.stop(); });

interface Setup { swamp: number; bears: number[]; handSize: number }

/** Ben's main phase: a Swamp, two Grizzly Bears in his graveyard, Raise Dead in hand. */
async function setUp(t: Table): Promise<Setup> {
  const { host } = t;
  await setPhase(t, "PreCombatMain", t.me);
  const [swamp] = await create(t, "Swamp", t.me, "Battlefield");
  const bears = await create(t, "Grizzly Bears", t.me, "Graveyard", 2);
  await create(t, "Raise Dead", t.me, "Hand");
  await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
  const handSize = host.state!.players[t.me].hand.length;
  return { swamp, bears, handSize };
}

/** Ben picks Raise Dead up, casts it at the first Bears and taps the Swamp himself; the cast waits at Pay. */
async function castAndTap(page: Page, { swamp, bears }: Setup): Promise<void> {
  const card = page.locator(".tt-hand").getByRole("button", { name: "Raise Dead" });
  await expect(card).toBeVisible();
  await page.waitForTimeout(500);
  await card.click();
  await page.waitForTimeout(500);
  await mainButton(page, "Cast Raise Dead").click();
  const pick = page.getByRole("dialog").locator(`[data-object-id="${bears[0]}"]`);
  await expect(pick).toBeVisible();
  await pick.click();
  await expect(page.getByRole("button", { name: "Pay", exact: true })).toBeVisible();
  await cardShowing(page, swamp).click();
  // Ben's own table shows the Swamp tapped: his view is not held back.
  await expect(cardShowing(page, swamp)).toHaveClass(/tt-tapped/);
}

/**
 * A point Ana is known to have passed: she puts a card of her own on the
 * battlefield and waits to see it, so every snapshot from before it, Ben's
 * steps included, is in her recording.
 */
async function syncWithAna(t: Table): Promise<void> {
  await create(t, "Grizzly Bears", t.host.player, "Battlefield");
  await t.host.until("Ana's own Bears", () => anasBears(t.host.state!, t) === 1);
}

function anasBears(state: GameState, t: Table): number {
  return Object.values(state.objects).filter((o) => o.name === "Grizzly Bears" && o.zone === "Battlefield" && o.owner === t.host.player).length;
}

/** What Ana was shown of the cast in `seen`: anything that gives it away, described. */
function giveaways(seen: Received[], t: Table, { swamp, handSize }: Setup): string[] {
  const found: string[] = [];
  for (const [i, { state, events, log }] of seen.entries()) {
    if (state.stack.length > 0) found.push(`#${i}: a stack of ${state.stack.length}`);
    if (state.objects[String(swamp)]?.tapped) found.push(`#${i}: the Swamp tapped`);
    if (state.players[t.me].hand.length !== handSize) found.push(`#${i}: Ben's hand at ${state.players[t.me].hand.length}`);
    if (state.waiting_for.type !== "Priority") found.push(`#${i}: waiting for ${state.waiting_for.type}`);
    if (state.pending_cast) found.push(`#${i}: a pending cast`);
    // Nothing else happens in the game meanwhile: any event or log line is the cast's.
    if (events.length > 0 || log.length > 0) found.push(`#${i}: ${events.length} events, ${log.length} log lines`);
  }
  return found;
}

test.describe("a cast the opponent hasn't been shown yet", () => {
  test("Ana sees nothing of a cast Ben backs out of", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const setup = await setUp(t);
      const seen = host.record();
      await castAndTap(page, setup);

      await page.getByRole("button", { name: "Cancel", exact: true }).click();
      await expect(page.locator(".tt-hand").getByRole("button", { name: "Raise Dead" })).toBeVisible();
      await expect(cardShowing(page, setup.swamp)).not.toHaveClass(/tt-tapped/);
      await syncWithAna(t);
      // Ana was sent the game's progress (each step of the cast moved it on), never its content.
      const steps = seen.slice(0, seen.findIndex((r) => anasBears(r.state, t) > 0));
      expect(steps.length).toBeGreaterThan(0);
      expect(giveaways(steps, t, setup)).toEqual([]);
      // After the cancel she sees the real board again, and it is the board she was shown.
      expect(host.state!.objects[String(setup.swamp)].tapped).toBe(false);
      expect(host.state!.players[t.me].hand.length).toBe(setup.handSize);
    } finally {
      await closeTable(t);
    }
  });

  test("once Ben pays, Ana sees the spell, its target, the tapped Swamp and the cast's events", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const setup = await setUp(t);
      const seen = host.record();
      await castAndTap(page, setup);
      await page.getByRole("button", { name: "Pay", exact: true }).click();
      await host.until("Raise Dead on Ana's stack", () => host.objectsNamed("Raise Dead", "Stack").length === 1);

      const shownAt = seen.findIndex((r) => r.state.stack.length > 0);
      expect(shownAt).toBeGreaterThan(0);
      expect(giveaways(seen.slice(0, shownAt), t, setup)).toEqual([]);
      const { state, events, log } = seen[shownAt];
      expect(state.objects[String(setup.swamp)].tapped).toBe(true);
      expect(state.players[t.me].hand.length).toBe(setup.handSize - 1);
      expect(JSON.stringify(state.stack[0])).toContain(String(setup.bears[0]));
      // Raise Dead costs {B}, which the Swamp Ben tapped himself paid: Pay taps
      // nothing, so the Swamp's tap in this update is one that was held back.
      const swampTapped = events.some((e) => {
        const text = JSON.stringify(e);
        return /"(PermanentTapped|TappedForMana)"/.test(text) && new RegExp(`:${setup.swamp}\\b`).test(text);
      });
      expect(swampTapped).toBe(true);
      expect(JSON.stringify([events, log])).toContain("Raise Dead");
    } finally {
      await closeTable(t);
    }
  });

  test("a Pathway reaches Ana with its lines once Ben has chosen its face", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      await setPhase(t, "PreCombatMain", t.me);
      await create(t, "Cragcrown Pathway", t.me, "Hand");
      await host.until("the browser seat's priority", () => host.waitingSeat() === t.me);
      const handSize = host.state!.players[t.me].hand.length;
      const seen = host.record();

      const card = page.locator(".tt-hand").getByRole("button", { name: "Cragcrown Pathway" });
      await expect(card).toBeVisible();
      await page.waitForTimeout(500);
      await card.click();
      await page.waitForTimeout(500);
      await mainButton(page, "Play Cragcrown Pathway").click();
      // The face is a choice made before the land is played: Ana is not shown it.
      await page.getByRole("dialog").getByRole("button", { name: /Timbercrown Pathway/ }).click();
      const played = (state: GameState) => Object.values(state.objects).some((o) => /Pathway/.test(o.name) && o.zone === "Battlefield");
      await host.until("the Pathway on Ana's battlefield", () => played(host.state!));

      const shownAt = seen.findIndex((r) => played(r.state));
      expect(shownAt, "Ana was sent the face choice's step, held").toBeGreaterThan(0);
      for (const [i, { state, events, log }] of seen.slice(0, shownAt).entries()) {
        expect(state.waiting_for.type, `#${i}`).toBe("Priority");
        expect(state.players[t.me].hand.length, `#${i}`).toBe(handSize);
        expect(events.length + log.length, `#${i}`).toBe(0);
      }
      // A land played is a play made, not one backed out of: its lines come with it.
      const { events, log } = seen[shownAt];
      expect(JSON.stringify([events, log])).toContain("Timbercrown Pathway");
    } finally {
      await closeTable(t);
    }
  });

  test("Ana coming back on a new connection mid-cast is shown the board from before it", async ({ browser }) => {
    const t = await sandboxGame(browser, server, deck);
    try {
      const { host, guest } = t;
      const page = guest.page;
      const setup = await setUp(t);
      await castAndTap(page, setup);

      const seen = host.record();
      await host.reconnect();
      expect(seen.length).toBeGreaterThan(0);
      expect(giveaways(seen, t, setup)).toEqual([]);
      expect(host.legal.length, "nothing for Ana to do while Ben casts").toBe(0);

      // The cast goes on to reach her new connection whole.
      await page.getByRole("button", { name: "Pay", exact: true }).click();
      await host.until("Raise Dead on Ana's stack", () => host.objectsNamed("Raise Dead", "Stack").length === 1);
      const shown = seen.find((r) => r.state.stack.length > 0)!;
      expect(shown.state.objects[String(setup.swamp)].tapped).toBe(true);
      expect(JSON.stringify([shown.events, shown.log])).toContain("Raise Dead");
    } finally {
      await closeTable(t);
    }
  });
});
